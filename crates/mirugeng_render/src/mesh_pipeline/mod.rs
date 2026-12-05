//! Vulkan 1.3 Dynamic Rendering Greedy-Meshed Micro-Voxel Grafik Hattı.
//!
//! Alt modüller:
//! - [`culling`]: 6-düzlem Frustum Culling, chunk çizim kayıtları ve istatistikler
//! - [`gpu_resources`]: `GpuBuf`, `RenderTargetImage`, `ShadowMapArray` ve dinamik chunk tamponları
//! - [`pipelines`]: SPIR-V yükleyici, CSM gölge hattı ve grafik pipeline kurucuları

mod arena;
mod bloom;
mod cull_hiz;
mod culling;
mod gpu_resources;
mod pipelines;
mod ssr_ssgi;

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use ash::vk;
use bytemuck::{Pod, Zeroable};
use glam::{DVec3, Mat4};
use gpu_allocator::MemoryLocation;

use crate::context::{VulkanContext, FRAMES_IN_FLIGHT};
use crate::flora::{
    build_flora_mesh_atlas, FloraInstance, FloraMeshRange, FLORA_SPECIES_COUNT, SPECIES_BUSH,
};
use crate::hud::HUD_BYTES;

use arena::{
    ArenaDynamicChunk, ArenaSlice, FreeListArena, GpuChunkMeta, PendingDmaBlob, ARENA_INDEX_CAP,
    ARENA_VERTEX_CAP, MAX_MDI_DRAWS, STAGING_RING_BYTES,
};
use bloom::BloomResources;
use cull_hiz::HizCullResources;
use ssr_ssgi::SsrSsgiResources;
pub use culling::{ChunkDrawRecord, DynamicChunkUpload, MeshFrameStats};
use culling::{aabb_in_frustum, extract_frustum_planes};
use gpu_resources::{GpuBuf, RenderTargetImage, ShadowMapArray};
use pipelines::{
    build_flora_pipeline, build_flora_shadow_pipeline, build_graphics_pipeline,
    build_shadow_pipeline, build_weather_pipeline, create_shader_module,
};

/// Maksimum GPU-Instanced bitki/ağaç/çimen örneği (32,768 × 32 B = 1.0 MB).
pub const MAX_FLORA_INSTANCES: usize = 32_768;

/// Gölge haritası çözünürlüğü (2048x2048 x 2 kademe, donanımsal PCF).
pub const SHADOW_MAP_RES: u32 = 2048;
/// 4 Aşamalı Tektonik Gezegen Atlası GPU SSBO boyutu (`512 × 256 × vec4<f32>` = 2.0 MB).
pub const PLANET_ATLAS_BYTES: usize = 512 * 256 * 16;

/// `voxel_mesh.vert/frag`, `shadow_depth.vert`, `volumetric_clouds.frag` ve `sky_hud.frag` `SceneUBO` (`binding = 0`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct MeshSceneUniforms {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub light_vp: [[[f32; 4]; 4]; 2],
    pub cam_pos_time: [f32; 4],
    pub sun_dir_intensity: [f32; 4],
    pub fog_color_density: [f32; 4],
    /// `x`: width, `y`: height, `z`: hud_enabled (1/0), `w`: wireframe (1/0)
    pub screen_hud_params: [f32; 4],
    /// `x`: c0_dist, `y`: c1_dist, `z`: shadow_enabled (1/0), `w`: 1.0 / SHADOW_MAP_RES
    pub shadow_params: [f32; 4],
    /// `x`: planet seed offset X (m), `y`: planet seed offset Z (m), `z,w`: reserved
    pub planet_seed_params: [f32; 4],
    /// `xyz`: kamera-göreli fırça küresi merkezi (m), `w`: yarıçap (m, 0.0 = gizli)
    pub brush_sphere: [f32; 4],
    /// `x`: rain_intensity (0..1), `y`: snow_intensity (0..1), `z`: wetness (0..1), `w`: snow_cover (0..1)
    pub weather_params: [f32; 4],
    /// `x`: wind_x (m/s), `y`: wind_z (m/s), `z`: precip_time (s), `w`: lightning_flash (0..1+)
    pub wind_params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct MeshPushConstants {
    origin_scale: [f32; 4],
    /// `[0]`: shadow cascade idx, `[1]`: LOD dither fade (`0` = opak hızlı yol, alt 16 bit = fade, bit 16 = fade-out), `[2..3]`: 0
    cascade_pad: [u32; 4],
}

pub struct VoxelMeshPipeline {
    color_target: RenderTargetImage,
    depth_target: RenderTargetImage,
    depth_sampler: vk::Sampler,
    shadow_map: ShadowMapArray,
    scene_ubos: [GpuBuf; FRAMES_IN_FLIGHT],
    hud_buffer: GpuBuf,
    planet_atlas_buffer: GpuBuf,
    /// Tek büyük saf VRAM (`GpuOnly`) Mega Vertex Buffer (128 MB) + Free-List Arena.
    arena_vb: GpuBuf,
    /// Tek büyük saf VRAM (`GpuOnly`) Mega Index Buffer (96 MB) + Free-List Arena.
    arena_ib: GpuBuf,
    vb_arena: FreeListArena,
    ib_arena: FreeListArena,
    /// Kare-başı sıfır-beklemeli Ring Staging Buffer (32 MB × `FRAMES_IN_FLIGHT`, `TRANSFER_SRC`).
    staging_buffers: [GpuBuf; FRAMES_IN_FLIGHT],
    /// `record_and_blit` başında (fence sonrası!) `staging_buffers[slot]`'a paketlenecek DMA kuyruğu.
    pending_dma: Vec<PendingDmaBlob>,
    /// Multi-Draw Indirect Chunk Metadata SSBO (`binding = 5`) ve Indirect Draw tamponları.
    chunk_meta_ssbos: [GpuBuf; FRAMES_IN_FLIGHT],
    indirect_buffers: [GpuBuf; FRAMES_IN_FLIGHT],
    flora_vertex_buffer: GpuBuf,
    flora_index_buffer: GpuBuf,
    flora_instance_buffer: GpuBuf,
    flora_ranges: [FloraMeshRange; FLORA_SPECIES_COUNT],
    flora_offsets: [u32; FLORA_SPECIES_COUNT],
    flora_counts: [u32; FLORA_SPECIES_COUNT],
    flora_anchor: DVec3,
    chunks: Vec<ChunkDrawRecord>,
    static_index_by_key: HashMap<(u8, i32, i32, i32), usize>,
    dynamic_chunks: HashMap<(u8, i32, i32, i32), ArenaDynamicChunk>,
    retired_vb_slices: [Vec<ArenaSlice>; FRAMES_IN_FLIGHT],
    retired_ib_slices: [Vec<ArenaSlice>; FRAMES_IN_FLIGHT],
    prev_visible_chunks: HashSet<(u8, i32, i32, i32)>,
    lod_fades: HashMap<(u8, i32, i32, i32), (f32, bool)>,
    lod_fade_initialized: bool,
    last_fade_instant: Instant,
    chunk_flash: HashMap<(u8, i32, i32, i32), f32>,
    last_cam_y: f32,
    last_weather_params: [f32; 4],
    descriptor_set_layout: vk::DescriptorSetLayout,
    descriptor_pool: vk::DescriptorPool,
    descriptor_sets: [vk::DescriptorSet; FRAMES_IN_FLIGHT],
    pipeline_layout: vk::PipelineLayout,
    shadow_pipeline: vk::Pipeline,
    flora_shadow_pipeline: vk::Pipeline,
    sky_pipeline: vk::Pipeline,
    solid_pipeline: vk::Pipeline,
    flora_pipeline: vk::Pipeline,
    weather_pipeline: vk::Pipeline,
    wireframe_pipeline: vk::Pipeline,
    water_pipeline: vk::Pipeline,
    cloud_pipeline: vk::Pipeline,
    hud_pipeline: vk::Pipeline,
    hiz_cull: HizCullResources,
    bloom: BloomResources,
    ssr_ssgi: SsrSsgiResources,
    destroyed: bool,
}

impl VoxelMeshPipeline {
    pub fn new(
        ctx: &VulkanContext,
        vertex_bytes: &[u8],
        index_bytes: &[u8],
        chunks: Vec<ChunkDrawRecord>,
    ) -> Result<Self, String> {
        let ext = ctx.swapchain.extent;
        let color_format = vk::Format::R8G8B8A8_UNORM;
        let depth_format = vk::Format::D32_SFLOAT;

        let color_target = RenderTargetImage::create(
            ctx,
            ext,
            color_format,
            vk::ImageUsageFlags::COLOR_ATTACHMENT
                | vk::ImageUsageFlags::TRANSFER_SRC
                | vk::ImageUsageFlags::STORAGE
                | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_color_target",
        )?;
        let depth_target = RenderTargetImage::create(
            ctx,
            ext,
            depth_format,
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::DEPTH,
            "mesh_depth_target",
        )?;
        let depth_sampler = unsafe {
            ctx.device
                .create_sampler(
                    &vk::SamplerCreateInfo::default()
                        .mag_filter(vk::Filter::NEAREST)
                        .min_filter(vk::Filter::NEAREST)
                        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .compare_enable(false),
                    None,
                )
                .map_err(|e| format!("Depth sampler hatasi: {e}"))?
        };
        let shadow_map = ShadowMapArray::create(ctx, SHADOW_MAP_RES)?;

        let scene_ubos = [
            GpuBuf::create(
                ctx,
                std::mem::size_of::<MeshSceneUniforms>() as u64,
                vk::BufferUsageFlags::UNIFORM_BUFFER,
                MemoryLocation::CpuToGpu,
                "mesh_scene_ubo_0",
            )?,
            GpuBuf::create(
                ctx,
                std::mem::size_of::<MeshSceneUniforms>() as u64,
                vk::BufferUsageFlags::UNIFORM_BUFFER,
                MemoryLocation::CpuToGpu,
                "mesh_scene_ubo_1",
            )?,
        ];
        let mut hud_buffer = GpuBuf::create(
            ctx,
            HUD_BYTES as u64,
            vk::BufferUsageFlags::STORAGE_BUFFER,
            MemoryLocation::CpuToGpu,
            "mesh_hud_overlay",
        )?;
        if let Some(alloc) = hud_buffer.allocation.as_mut() {
            if let Some(mapped) = alloc.mapped_slice_mut() {
                mapped[..HUD_BYTES].fill(0);
            }
        }
        let mut planet_atlas_buffer = GpuBuf::create(
            ctx,
            PLANET_ATLAS_BYTES as u64,
            vk::BufferUsageFlags::STORAGE_BUFFER,
            MemoryLocation::CpuToGpu,
            "mesh_planet_atlas",
        )?;
        if let Some(alloc) = planet_atlas_buffer.allocation.as_mut() {
            if let Some(mapped) = alloc.mapped_slice_mut() {
                mapped[..PLANET_ATLAS_BYTES].fill(0);
            }
        }

        // Tek büyük saf VRAM (`GpuOnly`) Mega-Buffer Arena (128 MB VB + 96 MB IB)
        let arena_vb = GpuBuf::create(
            ctx,
            ARENA_VERTEX_CAP as u64 * 8,
            vk::BufferUsageFlags::VERTEX_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            MemoryLocation::GpuOnly,
            "arena_mega_vb",
        )?;
        let arena_ib = GpuBuf::create(
            ctx,
            ARENA_INDEX_CAP as u64 * 4,
            vk::BufferUsageFlags::INDEX_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            MemoryLocation::GpuOnly,
            "arena_mega_ib",
        )?;
        let mut vb_arena = FreeListArena::new(ARENA_VERTEX_CAP);
        let mut ib_arena = FreeListArena::new(ARENA_INDEX_CAP);

        // Başlangıç statik chunk'larını arena offset 0'a tek seferlik kopyala
        let init_v_count = (vertex_bytes.len() / 8) as u32;
        let init_i_count = (index_bytes.len() / 4) as u32;
        if init_v_count > 0 {
            let _ = vb_arena.alloc(init_v_count);
            let mut stg = GpuBuf::create(
                ctx,
                vertex_bytes.len() as u64,
                vk::BufferUsageFlags::TRANSFER_SRC,
                MemoryLocation::CpuToGpu,
                "init_vb_stg",
            )?;
            if let Some(a) = stg.allocation.as_mut() {
                if let Some(m) = a.mapped_slice_mut() {
                    m[..vertex_bytes.len()].copy_from_slice(vertex_bytes);
                }
            }
            let copy = vk::BufferCopy {
                src_offset: 0,
                dst_offset: 0,
                size: vertex_bytes.len() as u64,
            };
            ctx.execute_immediate(|cmd| unsafe {
                ctx.device
                    .cmd_copy_buffer(cmd, stg.buffer, arena_vb.buffer, &[copy]);
            })?;
            stg.destroy(ctx);
        }
        if init_i_count > 0 {
            let _ = ib_arena.alloc(init_i_count);
            let mut stg = GpuBuf::create(
                ctx,
                index_bytes.len() as u64,
                vk::BufferUsageFlags::TRANSFER_SRC,
                MemoryLocation::CpuToGpu,
                "init_ib_stg",
            )?;
            if let Some(a) = stg.allocation.as_mut() {
                if let Some(m) = a.mapped_slice_mut() {
                    m[..index_bytes.len()].copy_from_slice(index_bytes);
                }
            }
            let copy = vk::BufferCopy {
                src_offset: 0,
                dst_offset: 0,
                size: index_bytes.len() as u64,
            };
            ctx.execute_immediate(|cmd| unsafe {
                ctx.device
                    .cmd_copy_buffer(cmd, stg.buffer, arena_ib.buffer, &[copy]);
            })?;
            stg.destroy(ctx);
        }

        // Kare-başı Ring Staging Buffer (16 MB × 2), ChunkMeta SSBO (binding=5) ve Multi-Draw Indirect tamponları
        let staging_buffers = [
            GpuBuf::create(
                ctx,
                STAGING_RING_BYTES,
                vk::BufferUsageFlags::TRANSFER_SRC,
                MemoryLocation::CpuToGpu,
                "staging_ring_0",
            )?,
            GpuBuf::create(
                ctx,
                STAGING_RING_BYTES,
                vk::BufferUsageFlags::TRANSFER_SRC,
                MemoryLocation::CpuToGpu,
                "staging_ring_1",
            )?,
        ];
        let meta_bytes = (MAX_MDI_DRAWS * 2 * std::mem::size_of::<GpuChunkMeta>()) as u64;
        let chunk_meta_ssbos = [
            GpuBuf::create(
                ctx,
                meta_bytes,
                vk::BufferUsageFlags::STORAGE_BUFFER,
                MemoryLocation::CpuToGpu,
                "chunk_meta_ssbo_0",
            )?,
            GpuBuf::create(
                ctx,
                meta_bytes,
                vk::BufferUsageFlags::STORAGE_BUFFER,
                MemoryLocation::CpuToGpu,
                "chunk_meta_ssbo_1",
            )?,
        ];
        let ind_bytes =
            (MAX_MDI_DRAWS * 4 * std::mem::size_of::<vk::DrawIndexedIndirectCommand>()) as u64;
        let indirect_buffers = [
            GpuBuf::create(
                ctx,
                ind_bytes,
                vk::BufferUsageFlags::INDIRECT_BUFFER | vk::BufferUsageFlags::STORAGE_BUFFER,
                MemoryLocation::CpuToGpu,
                "mdi_indirect_0",
            )?,
            GpuBuf::create(
                ctx,
                ind_bytes,
                vk::BufferUsageFlags::INDIRECT_BUFFER | vk::BufferUsageFlags::STORAGE_BUFFER,
                MemoryLocation::CpuToGpu,
                "mdi_indirect_1",
            )?,
        ];

        // Descriptor Set Layout (0: SceneUBO, 1: HudOverlay SSBO, 2: ShadowMap, 3: DepthTex, 4: PlanetAtlas SSBO, 5: ChunkMeta SSBO)
        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(2)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(3)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(4)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(5)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::VERTEX),
        ];
        let dsl_info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        let descriptor_set_layout = unsafe {
            ctx.device
                .create_descriptor_set_layout(&dsl_info, None)
                .map_err(|e| format!("Mesh DSL hatasi: {e}"))?
        };

        let pool_sizes = [
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::UNIFORM_BUFFER)
                .descriptor_count(FRAMES_IN_FLIGHT as u32),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(3 * FRAMES_IN_FLIGHT as u32),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(2 * FRAMES_IN_FLIGHT as u32),
        ];
        let pool_info = vk::DescriptorPoolCreateInfo::default()
            .max_sets(FRAMES_IN_FLIGHT as u32)
            .pool_sizes(&pool_sizes);
        let descriptor_pool = unsafe {
            ctx.device
                .create_descriptor_pool(&pool_info, None)
                .map_err(|e| format!("Mesh DescriptorPool hatasi: {e}"))?
        };
        let alloc_layouts = [descriptor_set_layout; FRAMES_IN_FLIGHT];
        let alloc_sets = unsafe {
            ctx.device
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(descriptor_pool)
                        .set_layouts(&alloc_layouts),
                )
                .map_err(|e| format!("Mesh DescriptorSet hatasi: {e}"))?
        };
        let descriptor_sets = [alloc_sets[0], alloc_sets[1]];
        let set_layouts = [descriptor_set_layout];

        let hud_info = vk::DescriptorBufferInfo::default()
            .buffer(hud_buffer.buffer)
            .offset(0)
            .range(hud_buffer.size);
        let atlas_info = vk::DescriptorBufferInfo::default()
            .buffer(planet_atlas_buffer.buffer)
            .offset(0)
            .range(planet_atlas_buffer.size);
        let shadow_img_info = vk::DescriptorImageInfo::default()
            .sampler(shadow_map.sampler)
            .image_view(shadow_map.array_view)
            .image_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL);
        let depth_img_info = vk::DescriptorImageInfo::default()
            .sampler(depth_sampler)
            .image_view(depth_target.view)
            .image_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL);
        for fi in 0..FRAMES_IN_FLIGHT {
            let ubo_info = vk::DescriptorBufferInfo::default()
                .buffer(scene_ubos[fi].buffer)
                .offset(0)
                .range(scene_ubos[fi].size);
            let meta_info = vk::DescriptorBufferInfo::default()
                .buffer(chunk_meta_ssbos[fi].buffer)
                .offset(0)
                .range(chunk_meta_ssbos[fi].size);
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_set(descriptor_sets[fi])
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .buffer_info(std::slice::from_ref(&ubo_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(descriptor_sets[fi])
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(std::slice::from_ref(&hud_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(descriptor_sets[fi])
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&shadow_img_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(descriptor_sets[fi])
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&depth_img_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(descriptor_sets[fi])
                    .dst_binding(4)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(std::slice::from_ref(&atlas_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(descriptor_sets[fi])
                    .dst_binding(5)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(std::slice::from_ref(&meta_info)),
            ];
            unsafe {
                ctx.device.update_descriptor_sets(&writes, &[]);
            }
        }

        // Ortak 32 bayt push constant (MeshPushConstants)
        let push_range = vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)
            .offset(0)
            .size(std::mem::size_of::<MeshPushConstants>() as u32);
        let pipeline_layout = unsafe {
            ctx.device
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default()
                        .set_layouts(&set_layouts)
                        .push_constant_ranges(std::slice::from_ref(&push_range)),
                    None,
                )
                .map_err(|e| format!("Mesh PipelineLayout hatasi: {e}"))?
        };

        // Shader modüllerini yükle
        let shadow_vs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/shadow_depth.vert.spv")),
        )?;
        let mesh_vs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/voxel_mesh.vert.spv")),
        )?;
        let mesh_fs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/voxel_mesh.frag.spv")),
        )?;
        let sky_vs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/sky_hud.vert.spv")),
        )?;
        let sky_fs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/sky_hud.frag.spv")),
        )?;
        let cloud_fs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/volumetric_clouds.frag.spv")),
        )?;
        let flora_vs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/flora.vert.spv")),
        )?;
        let flora_fs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/flora.frag.spv")),
        )?;
        let flora_shadow_vs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/flora_shadow.vert.spv")),
        )?;
        let weather_vs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/weather.vert.spv")),
        )?;
        let weather_fs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/weather.frag.spv")),
        )?;

        let shadow_pipeline =
            build_shadow_pipeline(ctx, pipeline_layout, shadow_vs, depth_format)?;
        let flora_shadow_pipeline =
            build_flora_shadow_pipeline(ctx, pipeline_layout, flora_shadow_vs, depth_format)?;
        let flora_pipeline = build_flora_pipeline(
            ctx,
            pipeline_layout,
            flora_vs,
            flora_fs,
            color_format,
            depth_format,
        )?;
        let weather_pipeline = build_weather_pipeline(
            ctx,
            pipeline_layout,
            weather_vs,
            weather_fs,
            color_format,
            depth_format,
        )?;

        let (flora_verts, flora_idxs, flora_ranges) = build_flora_mesh_atlas();
        let flora_vertex_buffer = GpuBuf::upload_gpu_only(
            ctx,
            bytemuck::cast_slice(&flora_verts),
            vk::BufferUsageFlags::VERTEX_BUFFER,
            "flora_vb",
        )?;
        let flora_index_buffer = GpuBuf::upload_gpu_only(
            ctx,
            bytemuck::cast_slice(&flora_idxs),
            vk::BufferUsageFlags::INDEX_BUFFER,
            "flora_ib",
        )?;
        let flora_instance_buffer = GpuBuf::create(
            ctx,
            (MAX_FLORA_INSTANCES * std::mem::size_of::<FloraInstance>()) as u64,
            vk::BufferUsageFlags::VERTEX_BUFFER,
            MemoryLocation::CpuToGpu,
            "flora_inst",
        )?;

        let solid_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            mesh_vs,
            mesh_fs,
            color_format,
            depth_format,
            true,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::NONE,
            true,
            true,
            false,
        )?;
        let wireframe_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            mesh_vs,
            mesh_fs,
            color_format,
            depth_format,
            true,
            vk::PolygonMode::LINE,
            vk::CullModeFlags::NONE,
            true,
            true,
            false,
        )?;
        let water_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            mesh_vs,
            mesh_fs,
            color_format,
            depth_format,
            true,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::NONE,
            true,
            false,
            true,
        )?;
        let sky_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            sky_vs,
            sky_fs,
            color_format,
            depth_format,
            false,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::NONE,
            false,
            false,
            false,
        )?;
        let cloud_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            sky_vs,
            cloud_fs,
            color_format,
            vk::Format::UNDEFINED,
            false,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::NONE,
            false,
            false,
            true,
        )?;
        let hud_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            sky_vs,
            sky_fs,
            color_format,
            vk::Format::UNDEFINED,
            false,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::NONE,
            false,
            false,
            true,
        )?;

        unsafe {
            ctx.device.destroy_shader_module(shadow_vs, None);
            ctx.device.destroy_shader_module(mesh_vs, None);
            ctx.device.destroy_shader_module(mesh_fs, None);
            ctx.device.destroy_shader_module(sky_vs, None);
            ctx.device.destroy_shader_module(sky_fs, None);
            ctx.device.destroy_shader_module(cloud_fs, None);
            ctx.device.destroy_shader_module(flora_vs, None);
            ctx.device.destroy_shader_module(flora_fs, None);
            ctx.device.destroy_shader_module(flora_shadow_vs, None);
            ctx.device.destroy_shader_module(weather_vs, None);
            ctx.device.destroy_shader_module(weather_fs, None);
        }

        let static_index_by_key: HashMap<(u8, i32, i32, i32), usize> = chunks
            .iter()
            .enumerate()
            .map(|(i, c)| (c.key, i))
            .collect();

        let hiz_cull = HizCullResources::create(
            ctx,
            ext,
            depth_target.view,
            &scene_ubos,
            &chunk_meta_ssbos,
            &indirect_buffers,
        )?;
        let bloom = BloomResources::create(ctx, ext, color_target.view)?;
        let ssr_ssgi = SsrSsgiResources::create(
            ctx,
            ext,
            &scene_ubos,
            depth_target.view,
            color_target.view,
        )?;

        Ok(Self {
            color_target,
            depth_target,
            depth_sampler,
            shadow_map,
            scene_ubos,
            hud_buffer,
            planet_atlas_buffer,
            arena_vb,
            arena_ib,
            vb_arena,
            ib_arena,
            staging_buffers,
            pending_dma: Vec::with_capacity(256),
            chunk_meta_ssbos,
            indirect_buffers,
            flora_vertex_buffer,
            flora_index_buffer,
            flora_instance_buffer,
            flora_ranges,
            flora_offsets: [0; FLORA_SPECIES_COUNT],
            flora_counts: [0; FLORA_SPECIES_COUNT],
            flora_anchor: DVec3::ZERO,
            chunks,
            static_index_by_key,
            dynamic_chunks: HashMap::new(),
            retired_vb_slices: std::array::from_fn(|_| Vec::new()),
            retired_ib_slices: std::array::from_fn(|_| Vec::new()),
            prev_visible_chunks: HashSet::new(),
            lod_fades: HashMap::new(),
            lod_fade_initialized: false,
            last_fade_instant: Instant::now(),
            chunk_flash: HashMap::new(),
            last_cam_y: 0.0,
            last_weather_params: [0.0; 4],
            descriptor_set_layout,
            descriptor_pool,
            descriptor_sets,
            pipeline_layout,
            shadow_pipeline,
            flora_shadow_pipeline,
            sky_pipeline,
            solid_pipeline,
            flora_pipeline,
            weather_pipeline,
            wireframe_pipeline,
            water_pipeline,
            cloud_pipeline,
            hud_pipeline,
            hiz_cull,
            bloom,
            ssr_ssgi,
            destroyed: false,
        })
    }

    pub fn set_ssr_enabled(&mut self, enabled: bool) {
        self.ssr_ssgi.enabled = enabled;
    }

    pub fn move_dynamic_chunk_origin(
        &mut self,
        key: (u8, i32, i32, i32),
        new_origin: [f32; 3],
        span_m: f32,
    ) {
        if let Some(dch) = self.dynamic_chunks.get_mut(&key) {
            dch.origin = new_origin;
            dch.aabb_min = new_origin;
            dch.aabb_max = [
                new_origin[0] + span_m,
                new_origin[1] + span_m,
                new_origin[2] + span_m,
            ];
        }
    }

    /// 8 biyom bitki/ağaç/çimen türünün GPU-Instanced tamponunu günceller (< 0.1 ms, zero-stall).
    pub fn update_flora_instances(
        &mut self,
        anchor: DVec3,
        species_lists: &[Vec<FloraInstance>; FLORA_SPECIES_COUNT],
    ) {
        self.flora_anchor = anchor;
        let mut packed: Vec<FloraInstance> = Vec::with_capacity(MAX_FLORA_INSTANCES);
        for sp in 0..FLORA_SPECIES_COUNT {
            let start = packed.len() as u32;
            let avail = MAX_FLORA_INSTANCES.saturating_sub(packed.len());
            let take = species_lists[sp].len().min(avail);
            packed.extend_from_slice(&species_lists[sp][..take]);
            self.flora_offsets[sp] = start;
            self.flora_counts[sp] = take as u32;
        }
        if !packed.is_empty() {
            let bytes = bytemuck::cast_slice(&packed);
            if let Some(alloc) = self.flora_instance_buffer.allocation.as_mut() {
                if let Some(mapped) = alloc.mapped_slice_mut() {
                    mapped[..bytes.len()].copy_from_slice(bytes);
                }
            }
        }
    }

    /// Sıfır-beklemeli (zero-stall) Arena + Ring Staging chunk ekleme/güncelleme:
    /// Ayrı `vk::Buffer` açmaz, `queue_wait_idle` çağırmaz; yeni köşe/indeksler Ring Staging Buffer'a yazılır
    /// ve kare başında tek `cmd_copy_buffer` ile saf `GpuOnly` Mega-Buffer Arena'ya aktarılır!
    pub fn update_dynamic_chunks(
        &mut self,
        ctx: &VulkanContext,
        uploads: &[DynamicChunkUpload<'_>],
    ) -> Result<(), String> {
        if uploads.is_empty() {
            return Ok(());
        }
        let slot = ctx.current_frame % FRAMES_IN_FLIGHT;
        let retire_chunk = |old: ArenaDynamicChunk,
                            rv: &mut Vec<ArenaSlice>,
                            ri: &mut Vec<ArenaSlice>| {
            if let Some(s) = old.solid_vb {
                rv.push(s);
            }
            if let Some(s) = old.solid_ib {
                ri.push(s);
            }
            if let Some(s) = old.water_vb {
                rv.push(s);
            }
            if let Some(s) = old.water_ib {
                ri.push(s);
            }
        };

        for up in uploads {
            if let Some(&idx) = self.static_index_by_key.get(&up.key) {
                let ch = &mut self.chunks[idx];
                if !ch.disabled {
                    ch.disabled = true;
                    if ch.vertex_count > 0 {
                        self.retired_vb_slices[slot].push(ArenaSlice {
                            offset: ch.vertex_offset as u32,
                            len: ch.vertex_count,
                        });
                    }
                    if ch.index_count > 0 {
                        self.retired_ib_slices[slot].push(ArenaSlice {
                            offset: ch.index_offset,
                            len: ch.index_count,
                        });
                    }
                    if ch.water_vertex_count > 0 {
                        self.retired_vb_slices[slot].push(ArenaSlice {
                            offset: ch.water_vertex_offset as u32,
                            len: ch.water_vertex_count,
                        });
                    }
                    if ch.water_index_count > 0 {
                        self.retired_ib_slices[slot].push(ArenaSlice {
                            offset: ch.water_index_offset,
                            len: ch.water_index_count,
                        });
                    }
                }
            }
            if let Some(old) = self.dynamic_chunks.remove(&up.key) {
                retire_chunk(
                    old,
                    &mut self.retired_vb_slices[slot],
                    &mut self.retired_ib_slices[slot],
                );
            }
            if up.index_count == 0 && up.water_index_count == 0 {
                continue;
            }

            let queue_dma = |key: (u8, i32, i32, i32),
                             bytes: &[u8],
                             dst_is_index: bool,
                             dst_elem_off: u32,
                             elem_size: u64,
                             pending: &mut Vec<PendingDmaBlob>| {
                if bytes.is_empty() {
                    return;
                }
                pending.push(PendingDmaBlob {
                    key,
                    dst_is_index,
                    dst_offset: dst_elem_off as u64 * elem_size,
                    bytes: bytes.to_vec(),
                });
            };

            let (solid_vb, solid_ib) = if up.index_count > 0 {
                let v_cnt = (up.vertex_bytes.len() / 8) as u32;
                let i_cnt = (up.index_bytes.len() / 4) as u32;
                match (self.vb_arena.alloc(v_cnt), self.ib_arena.alloc(i_cnt)) {
                    (Some(vs), Some(is)) => {
                        queue_dma(up.key, up.vertex_bytes, false, vs.offset, 8, &mut self.pending_dma);
                        queue_dma(up.key, up.index_bytes, true, is.offset, 4, &mut self.pending_dma);
                        (Some(vs), Some(is))
                    }
                    (Some(vs), None) => {
                        eprintln!("[Mirugeng] UYARI: ib_arena doldu (used={})!", self.ib_arena.used_elements());
                        self.vb_arena.free(vs);
                        (None, None)
                    }
                    (None, Some(is)) => {
                        eprintln!("[Mirugeng] UYARI: vb_arena doldu (used={})!", self.vb_arena.used_elements());
                        self.ib_arena.free(is);
                        (None, None)
                    }
                    (None, None) => {
                        eprintln!("[Mirugeng] UYARI: vb_arena & ib_arena doldu!");
                        (None, None)
                    }
                }
            } else {
                (None, None)
            };

            let (water_vb, water_ib) = if up.water_index_count > 0 {
                let v_cnt = (up.water_vertex_bytes.len() / 8) as u32;
                let i_cnt = (up.water_index_bytes.len() / 4) as u32;
                match (self.vb_arena.alloc(v_cnt), self.ib_arena.alloc(i_cnt)) {
                    (Some(vs), Some(is)) => {
                        queue_dma(
                            up.key,
                            up.water_vertex_bytes,
                            false,
                            vs.offset,
                            8,
                            &mut self.pending_dma,
                        );
                        queue_dma(
                            up.key,
                            up.water_index_bytes,
                            true,
                            is.offset,
                            4,
                            &mut self.pending_dma,
                        );
                        (Some(vs), Some(is))
                    }
                    (Some(vs), None) => {
                        eprintln!("[Mirugeng] UYARI: ib_arena doldu (used={})!", self.ib_arena.used_elements());
                        self.vb_arena.free(vs);
                        (None, None)
                    }
                    (None, Some(is)) => {
                        eprintln!("[Mirugeng] UYARI: vb_arena doldu (used={})!", self.vb_arena.used_elements());
                        self.ib_arena.free(is);
                        (None, None)
                    }
                    (None, None) => {
                        eprintln!("[Mirugeng] UYARI: vb_arena & ib_arena doldu!");
                        (None, None)
                    }
                }
            } else {
                (None, None)
            };

            let solid_ic = if solid_vb.is_some() && solid_ib.is_some() {
                up.index_count
            } else {
                0
            };
            let water_ic = if water_vb.is_some() && water_ib.is_some() {
                up.water_index_count
            } else {
                0
            };
            if solid_ic == 0 && water_ic == 0 {
                continue;
            }

            self.dynamic_chunks.insert(
                up.key,
                ArenaDynamicChunk {
                    key: up.key,
                    origin: up.origin,
                    voxel_m: up.voxel_m,
                    aabb_min: up.origin,
                    aabb_max: [
                        up.origin[0] + up.span_m,
                        up.origin[1] + up.span_m,
                        up.origin[2] + up.span_m,
                    ],
                    solid_vb,
                    solid_ib,
                    solid_index_count: solid_ic,
                    water_vb,
                    water_ib,
                    water_index_count: water_ic,
                    voxel_count: up.voxel_count,
                    gpu_ready: false,
                },
            );
        }
        Ok(())
    }

    /// Menzil dışına çıkan chunk'ların Arena dilimlerini 2-kare ertelenmiş serbest bırakma kuyruğuna alır.
    pub fn evict_chunks(&mut self, ctx: &VulkanContext, keys: &[(u8, i32, i32, i32)]) {
        if keys.is_empty() {
            return;
        }
        let slot = ctx.current_frame % FRAMES_IN_FLIGHT;
        for key in keys {
            self.prev_visible_chunks.remove(key);
            self.lod_fades.remove(key);
            if let Some(&idx) = self.static_index_by_key.get(key) {
                let ch = &mut self.chunks[idx];
                if !ch.disabled {
                    ch.disabled = true;
                    if ch.vertex_count > 0 {
                        self.retired_vb_slices[slot].push(ArenaSlice {
                            offset: ch.vertex_offset as u32,
                            len: ch.vertex_count,
                        });
                    }
                    if ch.index_count > 0 {
                        self.retired_ib_slices[slot].push(ArenaSlice {
                            offset: ch.index_offset,
                            len: ch.index_count,
                        });
                    }
                    if ch.water_vertex_count > 0 {
                        self.retired_vb_slices[slot].push(ArenaSlice {
                            offset: ch.water_vertex_offset as u32,
                            len: ch.water_vertex_count,
                        });
                    }
                    if ch.water_index_count > 0 {
                        self.retired_ib_slices[slot].push(ArenaSlice {
                            offset: ch.water_index_offset,
                            len: ch.water_index_count,
                        });
                    }
                }
            }
            if let Some(old) = self.dynamic_chunks.remove(key) {
                if let Some(s) = old.solid_vb {
                    self.retired_vb_slices[slot].push(s);
                }
                if let Some(s) = old.solid_ib {
                    self.retired_ib_slices[slot].push(s);
                }
                if let Some(s) = old.water_vb {
                    self.retired_vb_slices[slot].push(s);
                }
                if let Some(s) = old.water_ib {
                    self.retired_ib_slices[slot].push(s);
                }
            }
        }
    }

    /// `begin_frame` ilgili frame fence'ini bekledikten hemen sonra eski Arena dilimlerini güvenle serbest bırakır.
    pub fn flush_retired(&mut self, ctx: &VulkanContext) {
        let slot = ctx.current_frame % FRAMES_IN_FLIGHT;
        for s in self.retired_vb_slices[slot].drain(..) {
            self.vb_arena.free(s);
        }
        for s in self.retired_ib_slices[slot].drain(..) {
            self.ib_arena.free(s);
        }
    }

    /// Yeni dünya seed'inde (`R`) mevcut `GpuOnly` Mega-Buffer Arena'yı sıfırlayıp başlangıç chunk'larını yükler.
    pub fn replace_world_buffers(
        &mut self,
        ctx: &VulkanContext,
        vertex_bytes: &[u8],
        index_bytes: &[u8],
        chunks: Vec<ChunkDrawRecord>,
    ) -> Result<(), String> {
        unsafe {
            let _ = ctx.device.device_wait_idle();
        }
        self.vb_arena.reset();
        self.ib_arena.reset();
        self.dynamic_chunks.clear();
        self.pending_dma.clear();
        for fi in 0..FRAMES_IN_FLIGHT {
            self.retired_vb_slices[fi].clear();
            self.retired_ib_slices[fi].clear();
        }
        self.prev_visible_chunks.clear();
        self.lod_fades.clear();
        self.chunk_flash.clear();
        self.lod_fade_initialized = false;

        let init_v_count = (vertex_bytes.len() / 8) as u32;
        let init_i_count = (index_bytes.len() / 4) as u32;
        if init_v_count > 0 {
            let _ = self.vb_arena.alloc(init_v_count);
            let mut stg = GpuBuf::create(
                ctx,
                vertex_bytes.len() as u64,
                vk::BufferUsageFlags::TRANSFER_SRC,
                MemoryLocation::CpuToGpu,
                "rebuild_vb_stg",
            )?;
            if let Some(a) = stg.allocation.as_mut() {
                if let Some(m) = a.mapped_slice_mut() {
                    m[..vertex_bytes.len()].copy_from_slice(vertex_bytes);
                }
            }
            let copy = vk::BufferCopy {
                src_offset: 0,
                dst_offset: 0,
                size: vertex_bytes.len() as u64,
            };
            ctx.execute_immediate(|cmd| unsafe {
                ctx.device
                    .cmd_copy_buffer(cmd, stg.buffer, self.arena_vb.buffer, &[copy]);
            })?;
            stg.destroy(ctx);
        }
        if init_i_count > 0 {
            let _ = self.ib_arena.alloc(init_i_count);
            let mut stg = GpuBuf::create(
                ctx,
                index_bytes.len() as u64,
                vk::BufferUsageFlags::TRANSFER_SRC,
                MemoryLocation::CpuToGpu,
                "rebuild_ib_stg",
            )?;
            if let Some(a) = stg.allocation.as_mut() {
                if let Some(m) = a.mapped_slice_mut() {
                    m[..index_bytes.len()].copy_from_slice(index_bytes);
                }
            }
            let copy = vk::BufferCopy {
                src_offset: 0,
                dst_offset: 0,
                size: index_bytes.len() as u64,
            };
            ctx.execute_immediate(|cmd| unsafe {
                ctx.device
                    .cmd_copy_buffer(cmd, stg.buffer, self.arena_ib.buffer, &[copy]);
            })?;
            stg.destroy(ctx);
        }
        self.static_index_by_key = chunks
            .iter()
            .enumerate()
            .map(|(i, c)| (c.key, i))
            .collect();
        self.chunks = chunks;
        Ok(())
    }

    pub fn update_scene(&mut self, ctx: &VulkanContext, ubo: &MeshSceneUniforms) {
        self.last_cam_y = ubo.cam_pos_time[1];
        self.last_weather_params = ubo.weather_params;
        let slot = ctx.current_frame % FRAMES_IN_FLIGHT;
        if let Some(alloc) = self.scene_ubos[slot].allocation.as_mut() {
            if let Some(mapped) = alloc.mapped_slice_mut() {
                let bytes = bytemuck::bytes_of(ubo);
                mapped[..bytes.len()].copy_from_slice(bytes);
            }
        }
    }

    pub fn update_hud(&mut self, bytes: &[u8]) {
        if let Some(alloc) = self.hud_buffer.allocation.as_mut() {
            if let Some(mapped) = alloc.mapped_slice_mut() {
                let len = bytes.len().min(HUD_BYTES);
                mapped[..len].copy_from_slice(&bytes[..len]);
            }
        }
    }

    /// 512×256 4-aşamalı tektonik `PlanetAtlas` verisini GPU'ya anında (< 0.2 ms) yükler.
    pub fn update_planet_atlas(&mut self, rgba32f: &[[f32; 4]]) {
        let bytes = bytemuck::cast_slice(rgba32f);
        if let Some(alloc) = self.planet_atlas_buffer.allocation.as_mut() {
            if let Some(mapped) = alloc.mapped_slice_mut() {
                let len = bytes.len().min(PLANET_ATLAS_BYTES);
                mapped[..len].copy_from_slice(&bytes[..len]);
            }
        }
    }

    pub fn ensure_extent(&mut self, ctx: &VulkanContext) -> Result<(), String> {
        let target = ctx.swapchain.extent;
        if target.width == 0 || target.height == 0 || self.color_target.extent == target {
            return Ok(());
        }
        unsafe {
            ctx.device
                .device_wait_idle()
                .map_err(|e| format!("Mesh resize wait hatasi: {e}"))?;
        }
        self.color_target.destroy(ctx);
        self.depth_target.destroy(ctx);
        self.color_target = RenderTargetImage::create(
            ctx,
            target,
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageUsageFlags::COLOR_ATTACHMENT
                | vk::ImageUsageFlags::TRANSFER_SRC
                | vk::ImageUsageFlags::STORAGE
                | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_color_target",
        )?;
        self.depth_target = RenderTargetImage::create(
            ctx,
            target,
            vk::Format::D32_SFLOAT,
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::DEPTH,
            "mesh_depth_target",
        )?;
        let depth_img_info = vk::DescriptorImageInfo::default()
            .sampler(self.depth_sampler)
            .image_view(self.depth_target.view)
            .image_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL);
        for fi in 0..FRAMES_IN_FLIGHT {
            let depth_write = vk::WriteDescriptorSet::default()
                .dst_set(self.descriptor_sets[fi])
                .dst_binding(3)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(std::slice::from_ref(&depth_img_info));
            unsafe {
                ctx.device
                    .update_descriptor_sets(std::slice::from_ref(&depth_write), &[]);
            }
        }
        self.hiz_cull.resize(ctx, target, self.depth_target.view)?;
        self.bloom.resize(ctx, target, self.color_target.view)?;
        self.ssr_ssgi.resize(
            ctx,
            target,
            &self.scene_ubos,
            self.depth_target.view,
            self.color_target.view,
        )?;
        Ok(())
    }

    /// 2-Kademeli CSM Gölge Geçişi + Kamera-Merkezli (RTE) Frustum Culling + Geçici Bayer Dithering LOD Geçişi + Dynamic Rendering.
    #[allow(clippy::too_many_arguments)]
    pub fn record_and_blit(
        &mut self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        image_index: u32,
        cam_pos: DVec3,
        cull_cam_pos: DVec3,
        view_proj: Mat4,
        light_vps: [Mat4; 2],
        covered_parents: &HashSet<(u8, i32, i32, i32)>,
        wireframe: bool,
        shadows_enabled: bool,
        cloud_mode: u32,
        menu_open: bool,
        frustum_frozen: bool,
    ) -> MeshFrameStats {
        let rel_origin = |origin: [f32; 3]| -> [f32; 3] {
            [
                (origin[0] as f64 - cam_pos.x) as f32,
                (origin[1] as f64 - cam_pos.y) as f32,
                (origin[2] as f64 - cam_pos.z) as f32,
            ]
        };
        let rel_aabb = |min_b: [f32; 3], max_b: [f32; 3], ref_cam: DVec3| -> ([f32; 3], [f32; 3]) {
            (
                [
                    (min_b[0] as f64 - ref_cam.x) as f32,
                    (min_b[1] as f64 - ref_cam.y) as f32,
                    (min_b[2] as f64 - ref_cam.z) as f32,
                ],
                [
                    (max_b[0] as f64 - ref_cam.x) as f32,
                    (max_b[1] as f64 - ref_cam.y) as f32,
                    (max_b[2] as f64 - ref_cam.z) as f32,
                ],
            )
        };
        // Geçici Bayer Dithering LOD geçiş zamanlayıcısı (~0.32 sn pürüzsüz çapraz geçiş, sıfır kalıcı çift çizim!)
        let fade_dt = self.last_fade_instant.elapsed().as_secs_f32().min(0.05);
        self.last_fade_instant = Instant::now();
        self.chunk_flash.retain(|_, v| {
            *v -= fade_dt * 1.15;
            *v > 0.0
        });
        if !self.lod_fade_initialized {
            for ch in &self.chunks {
                if !ch.disabled && !covered_parents.contains(&ch.key) {
                    self.prev_visible_chunks.insert(ch.key);
                }
            }
            for &key in self.dynamic_chunks.keys() {
                if !covered_parents.contains(&key) {
                    self.prev_visible_chunks.insert(key);
                }
            }
            self.lod_fade_initialized = true;
        } else {
            let step = fade_dt * 3.125; // 1.0 / 0.32 sn
            self.lod_fades.retain(|_, (fade, fading_out)| {
                if *fading_out {
                    *fade -= step;
                    *fade > 0.0
                } else {
                    *fade += step;
                    *fade < 1.0
                }
            });
            for ch in &self.chunks {
                if ch.disabled {
                    continue;
                }
                let k = ch.key;
                let want_vis = !covered_parents.contains(&k);
                let was_vis = self.prev_visible_chunks.contains(&k);
                if want_vis && !was_vis {
                    self.prev_visible_chunks.insert(k);
                    let start = self.lod_fades.get(&k).map(|&(f, _)| f).unwrap_or(0.02);
                    self.lod_fades.insert(k, (start, false));
                } else if !want_vis && was_vis {
                    self.prev_visible_chunks.remove(&k);
                    let start = self.lod_fades.get(&k).map(|&(f, _)| f).unwrap_or(0.98);
                    self.lod_fades.insert(k, (start, true));
                }
            }
            for &k in self.dynamic_chunks.keys() {
                let want_vis = !covered_parents.contains(&k);
                let was_vis = self.prev_visible_chunks.contains(&k);
                if want_vis && !was_vis {
                    self.prev_visible_chunks.insert(k);
                    let start = self.lod_fades.get(&k).map(|&(f, _)| f).unwrap_or(0.02);
                    self.lod_fades.insert(k, (start, false));
                } else if !want_vis && was_vis {
                    self.prev_visible_chunks.remove(&k);
                    let start = self.lod_fades.get(&k).map(|&(f, _)| f).unwrap_or(0.98);
                    self.lod_fades.insert(k, (start, true));
                }
            }
        }

        let frame_slot = ctx.current_frame % FRAMES_IN_FLIGHT;
        let frame_desc_set = self.descriptor_sets[frame_slot];
        let swapchain_image = ctx.swapchain.images[image_index as usize];
        let ext = self.color_target.extent;
        let color_sub = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };
        let depth_sub = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::DEPTH,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };
        let shadow_sub = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::DEPTH,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 2,
        };

        // 0-A. Kare-başı sıfır-beklemeli Ring Staging -> GpuOnly Mega-Buffer Arena DMA kopyası!
        // `begin_frame` bu `frame_slot` fence'ini beklediği için `staging_buffers[frame_slot]` %100 boştur!
        if !self.pending_dma.is_empty() {
            let mut vb_copies: Vec<vk::BufferCopy> = Vec::new();
            let mut ib_copies: Vec<vk::BufferCopy> = Vec::new();
            let mut cursor: u64 = 0;
            let mut consumed = 0usize;

            if let Some(alloc) = self.staging_buffers[frame_slot].allocation.as_mut() {
                if let Some(mapped) = alloc.mapped_slice_mut() {
                    for blob in &self.pending_dma {
                        let src_off = (cursor + 7) & !7;
                        let sz = blob.bytes.len() as u64;
                        if src_off + sz > STAGING_RING_BYTES {
                            break;
                        }
                        mapped[src_off as usize..(src_off + sz) as usize]
                            .copy_from_slice(&blob.bytes);
                        let bc = vk::BufferCopy {
                            src_offset: src_off,
                            dst_offset: blob.dst_offset,
                            size: sz,
                        };
                        if blob.dst_is_index {
                            ib_copies.push(bc);
                        } else {
                            vb_copies.push(bc);
                        }
                        cursor = src_off + sz;
                        consumed += 1;
                    }
                }
            }
            if consumed > 0 {
                for blob in self.pending_dma.drain(..consumed) {
                    if let Some(dch) = self.dynamic_chunks.get_mut(&blob.key) {
                        dch.gpu_ready = true;
                        self.chunk_flash.insert(blob.key, 1.0);
                    }
                }
                // Eğer aynı key için kuyrukta hâlâ bekleyen başka DMA paketi varsa `gpu_ready = false` kalsın
                for blob in &self.pending_dma {
                    if let Some(dch) = self.dynamic_chunks.get_mut(&blob.key) {
                        dch.gpu_ready = false;
                    }
                }
                unsafe {
                    if !vb_copies.is_empty() {
                        ctx.device.cmd_copy_buffer(
                            cmd,
                            self.staging_buffers[frame_slot].buffer,
                            self.arena_vb.buffer,
                            &vb_copies,
                        );
                    }
                    if !ib_copies.is_empty() {
                        ctx.device.cmd_copy_buffer(
                            cmd,
                            self.staging_buffers[frame_slot].buffer,
                            self.arena_ib.buffer,
                            &ib_copies,
                        );
                    }
                    let mem_barrier = vk::MemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                        .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                        .dst_stage_mask(
                            vk::PipelineStageFlags2::VERTEX_INPUT
                                | vk::PipelineStageFlags2::VERTEX_SHADER,
                        )
                        .dst_access_mask(
                            vk::AccessFlags2::VERTEX_ATTRIBUTE_READ
                                | vk::AccessFlags2::INDEX_READ,
                        );
                    ctx.device.cmd_pipeline_barrier2(
                        cmd,
                        &vk::DependencyInfo::default()
                            .memory_barriers(std::slice::from_ref(&mem_barrier)),
                    );
                }
            }
        }

        // Atomik GPU-Ready LOD geçişi (0 Z-fighting!):
        // Herhangi bir ebeveynin (`covered_parents`) altındaki bir dinamik çocuk henüz Arena'ya kopyalanmadıysa
        // (`gpu_ready == false`), o ebeveyn bu karede kesinlikle çıkarılmaz ve eksik çocuklar gizli tutulur!
        let mut not_ready_parents: HashSet<(u8, i32, i32, i32)> = HashSet::new();
        for dch in self.dynamic_chunks.values() {
            if !dch.gpu_ready {
                let p_key = (
                    dch.key.0 + 1,
                    dch.key.1.div_euclid(2),
                    dch.key.2.div_euclid(2),
                    dch.key.3.div_euclid(2),
                );
                not_ready_parents.insert(p_key);
            }
        }
        let is_covered = |key: (u8, i32, i32, i32)| -> bool {
            if covered_parents.contains(&key) && !not_ready_parents.contains(&key) {
                return true;
            }
            let p_key = (
                key.0 + 1,
                key.1.div_euclid(2),
                key.2.div_euclid(2),
                key.3.div_euclid(2),
            );
            not_ready_parents.contains(&p_key)
        };
        let lod_fade_packed = |_key: (u8, i32, i32, i32)| -> u32 { 0 };

        // 0-B. Tüm Geçişler İçin Multi-Draw Indirect (MDI) Komutlarını + ChunkMeta SSBO'yu Tek Seferde Hazırla!
        let planes = extract_frustum_planes(view_proj);
        let mut stats = MeshFrameStats {
            total_chunks: (self.chunks.iter().filter(|c| !c.disabled).count()
                + self.dynamic_chunks.len()) as u32,
            ..Default::default()
        };

        let mut chunk_metas: Vec<GpuChunkMeta> = Vec::with_capacity(4096);
        let mut sh_cmds: [Vec<vk::DrawIndexedIndirectCommand>; 2] =
            [Vec::with_capacity(1024), Vec::with_capacity(1536)];
        let mut solid_cmds: Vec<vk::DrawIndexedIndirectCommand> = Vec::with_capacity(2048);
        let mut water_cmds: Vec<vk::DrawIndexedIndirectCommand> = Vec::with_capacity(512);

        let max_metas = MAX_MDI_DRAWS * 2;
        if self.last_cam_y <= 140_500.0 {
            if shadows_enabled && !wireframe {
                for (ci, &lvp) in light_vps.iter().enumerate() {
                    let sh_planes = extract_frustum_planes(lvp);
                    let shadow_lod_allowed = |lod: u8| -> bool {
                        if ci == 0 {
                            lod <= 2
                        } else {
                            lod <= 5
                        }
                    };
                    for ch in &self.chunks {
                        if ch.disabled
                            || ch.index_count == 0
                            || !shadow_lod_allowed(ch.key.0)
                            || is_covered(ch.key)
                            || sh_cmds[ci].len() >= MAX_MDI_DRAWS
                            || chunk_metas.len() >= max_metas
                        {
                            continue;
                        }
                        let (rmin, rmax) = rel_aabb(ch.aabb_min, ch.aabb_max, cam_pos);
                        if !aabb_in_frustum(&sh_planes, rmin, rmax) {
                            continue;
                        }
                        let ro = rel_origin(ch.origin);
                        let meta_idx = chunk_metas.len() as u32;
                        chunk_metas.push(GpuChunkMeta {
                            origin_scale: [ro[0], ro[1], ro[2], ch.voxel_m],
                            flags: [0, 0, 0, 0],
                            aabb_min: [0.0; 4],
                            aabb_max: [0.0; 4],
                        });
                        sh_cmds[ci].push(vk::DrawIndexedIndirectCommand {
                            index_count: ch.index_count,
                            instance_count: 1,
                            first_index: ch.index_offset,
                            vertex_offset: ch.vertex_offset,
                            first_instance: meta_idx,
                        });
                    }
                    for dch in self.dynamic_chunks.values() {
                        if dch.solid_index_count == 0
                            || !shadow_lod_allowed(dch.key.0)
                            || is_covered(dch.key)
                            || sh_cmds[ci].len() >= MAX_MDI_DRAWS
                            || chunk_metas.len() >= max_metas
                        {
                            continue;
                        }
                        let (rmin, rmax) = rel_aabb(dch.aabb_min, dch.aabb_max, cam_pos);
                        if !aabb_in_frustum(&sh_planes, rmin, rmax) {
                            continue;
                        }
                        if let (Some(vb), Some(ib)) = (dch.solid_vb, dch.solid_ib) {
                            let ro = rel_origin(dch.origin);
                            let meta_idx = chunk_metas.len() as u32;
                            let is_phys = if dch.key.1 <= -900_000 { 1u32 } else { 0u32 };
                            chunk_metas.push(GpuChunkMeta {
                                origin_scale: [ro[0], ro[1], ro[2], dch.voxel_m],
                                flags: [0, 0, is_phys, 0],
                                aabb_min: [0.0; 4],
                                aabb_max: [0.0; 4],
                            });
                            sh_cmds[ci].push(vk::DrawIndexedIndirectCommand {
                                index_count: dch.solid_index_count,
                                instance_count: 1,
                                first_index: ib.offset,
                                vertex_offset: vb.offset as i32,
                                first_instance: meta_idx,
                            });
                        }
                    }
                }
            }

            let is_frozen_cull = frustum_frozen;
            for ch in &self.chunks {
                let fade_u32 = lod_fade_packed(ch.key);
                if ch.disabled || (is_covered(ch.key) && fade_u32 == 0) {
                    continue;
                }
                let (rmin, rmax) = rel_aabb(ch.aabb_min, ch.aabb_max, cull_cam_pos);
                if is_frozen_cull && !aabb_in_frustum(&planes, rmin, rmax) {
                    stats.culled_chunks += 1;
                    continue;
                }
                stats.rendered_chunks += 1;
                stats.rendered_voxels += ch.voxel_count as u64;
                if chunk_metas.len() >= max_metas {
                    continue;
                }
                let ro = rel_origin(ch.origin);
                let flash_u32 = (self.chunk_flash.get(&ch.key).copied().unwrap_or(0.0).clamp(0.0, 1.0) * 65535.0).round() as u32;
                let meta_idx = chunk_metas.len() as u32;
                chunk_metas.push(GpuChunkMeta {
                    origin_scale: [ro[0], ro[1], ro[2], ch.voxel_m],
                    flags: [fade_u32, flash_u32, 0, 0],
                    aabb_min: [rmin[0], rmin[1], rmin[2], 0.0],
                    aabb_max: [rmax[0], rmax[1], rmax[2], 0.0],
                });
                if ch.index_count > 0 && solid_cmds.len() < MAX_MDI_DRAWS {
                    solid_cmds.push(vk::DrawIndexedIndirectCommand {
                        index_count: ch.index_count,
                        instance_count: 1,
                        first_index: ch.index_offset,
                        vertex_offset: ch.vertex_offset,
                        first_instance: meta_idx,
                    });
                    stats.rendered_triangles += (ch.index_count / 3) as u64;
                }
                if ch.water_index_count > 0 && !wireframe && water_cmds.len() < MAX_MDI_DRAWS {
                    water_cmds.push(vk::DrawIndexedIndirectCommand {
                        index_count: ch.water_index_count,
                        instance_count: 1,
                        first_index: ch.water_index_offset,
                        vertex_offset: ch.water_vertex_offset,
                        first_instance: meta_idx,
                    });
                    stats.rendered_triangles += (ch.water_index_count / 3) as u64;
                }
            }

            for dch in self.dynamic_chunks.values() {
                let fade_u32 = lod_fade_packed(dch.key);
                if is_covered(dch.key) && fade_u32 == 0 {
                    continue;
                }
                let (rmin, rmax) = rel_aabb(dch.aabb_min, dch.aabb_max, cull_cam_pos);
                if is_frozen_cull && !aabb_in_frustum(&planes, rmin, rmax) {
                    stats.culled_chunks += 1;
                    continue;
                }
                stats.rendered_chunks += 1;
                stats.rendered_voxels += dch.voxel_count as u64;
                if chunk_metas.len() >= max_metas {
                    continue;
                }
                let ro = rel_origin(dch.origin);
                let flash_u32 = (self.chunk_flash.get(&dch.key).copied().unwrap_or(0.0).clamp(0.0, 1.0) * 65535.0).round() as u32;
                let meta_idx = chunk_metas.len() as u32;
                let is_phys = if dch.key.1 <= -900_000 { 1u32 } else { 0u32 };
                chunk_metas.push(GpuChunkMeta {
                    origin_scale: [ro[0], ro[1], ro[2], dch.voxel_m],
                    flags: [fade_u32, flash_u32, is_phys, 0],
                    aabb_min: [rmin[0], rmin[1], rmin[2], 0.0],
                    aabb_max: [rmax[0], rmax[1], rmax[2], 0.0],
                });
                if dch.solid_index_count > 0 && solid_cmds.len() < MAX_MDI_DRAWS {
                    if let (Some(vb), Some(ib)) = (dch.solid_vb, dch.solid_ib) {
                        solid_cmds.push(vk::DrawIndexedIndirectCommand {
                            index_count: dch.solid_index_count,
                            instance_count: 1,
                            first_index: ib.offset,
                            vertex_offset: vb.offset as i32,
                            first_instance: meta_idx,
                        });
                        stats.rendered_triangles += (dch.solid_index_count / 3) as u64;
                    }
                }
                if dch.water_index_count > 0 && !wireframe && water_cmds.len() < MAX_MDI_DRAWS {
                    if let (Some(vb), Some(ib)) = (dch.water_vb, dch.water_ib) {
                        water_cmds.push(vk::DrawIndexedIndirectCommand {
                            index_count: dch.water_index_count,
                            instance_count: 1,
                            first_index: ib.offset,
                            vertex_offset: vb.offset as i32,
                            first_instance: meta_idx,
                        });
                        stats.rendered_triangles += (dch.water_index_count / 3) as u64;
                    }
                }
            }
        }

        if !chunk_metas.is_empty() {
            let bytes = bytemuck::cast_slice(&chunk_metas);
            if let Some(a) = self.chunk_meta_ssbos[frame_slot].allocation.as_mut() {
                if let Some(m) = a.mapped_slice_mut() {
                    m[..bytes.len()].copy_from_slice(bytes);
                }
            }
        }
        let cmd_stride = std::mem::size_of::<vk::DrawIndexedIndirectCommand>() as u64;
        let pass_stride = MAX_MDI_DRAWS as u64 * cmd_stride;
        let ind_offsets = [0u64, pass_stride, pass_stride * 2, pass_stride * 3];
        if let Some(a) = self.indirect_buffers[frame_slot].allocation.as_mut() {
            if let Some(m) = a.mapped_slice_mut() {
                let copy_cmds = |dst: &mut [u8], off: u64, list: &[vk::DrawIndexedIndirectCommand]| {
                    if !list.is_empty() {
                        let raw = unsafe {
                            std::slice::from_raw_parts(
                                list.as_ptr() as *const u8,
                                std::mem::size_of_val(list),
                            )
                        };
                        dst[off as usize..(off as usize + raw.len())].copy_from_slice(raw);
                    }
                };
                copy_cmds(m, ind_offsets[0], &sh_cmds[0]);
                copy_cmds(m, ind_offsets[1], &sh_cmds[1]);
                copy_cmds(m, ind_offsets[2], &solid_cmds);
                copy_cmds(m, ind_offsets[3], &water_cmds);
            }
        }
        let indirect_buf = self.indirect_buffers[frame_slot].buffer;

        // 0. 2-Kademeli Donanımsal Gölge Haritası Geçişi (Depth-Only, 2048x2048 x 2 — TEK MDI çağrısı!)
        unsafe {
            let shadow_to_att = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                .src_access_mask(vk::AccessFlags2::empty())
                .dst_stage_mask(
                    vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                        | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
                )
                .dst_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .image(self.shadow_map.image)
                .subresource_range(shadow_sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&shadow_to_att)),
            );

            if shadows_enabled && !wireframe && self.last_cam_y <= 140_500.0 {
                let sh_vp = vk::Viewport {
                    x: 0.0,
                    y: 0.0,
                    width: SHADOW_MAP_RES as f32,
                    height: SHADOW_MAP_RES as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                };
                let sh_sc = vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: vk::Extent2D {
                        width: SHADOW_MAP_RES,
                        height: SHADOW_MAP_RES,
                    },
                };

                for ci in 0..2 {
                    let sh_depth_att = vk::RenderingAttachmentInfo::default()
                        .image_view(self.shadow_map.layer_views[ci])
                        .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                        .load_op(vk::AttachmentLoadOp::CLEAR)
                        .store_op(vk::AttachmentStoreOp::STORE)
                        .clear_value(vk::ClearValue {
                            depth_stencil: vk::ClearDepthStencilValue {
                                depth: 1.0,
                                stencil: 0,
                            },
                        });
                    let sh_ri = vk::RenderingInfo::default()
                        .render_area(sh_sc)
                        .layer_count(1)
                        .depth_attachment(&sh_depth_att);

                    ctx.device.cmd_begin_rendering(cmd, &sh_ri);
                    ctx.device.cmd_set_viewport(cmd, 0, &[sh_vp]);
                    ctx.device.cmd_set_scissor(cmd, 0, &[sh_sc]);
                    ctx.device.cmd_bind_descriptor_sets(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        self.pipeline_layout,
                        0,
                        &[frame_desc_set],
                        &[],
                    );
                    if !sh_cmds[ci].is_empty() {
                        ctx.device.cmd_bind_pipeline(
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            self.shadow_pipeline,
                        );
                        ctx.device.cmd_bind_vertex_buffers(
                            cmd,
                            0,
                            &[self.arena_vb.buffer],
                            &[0],
                        );
                        ctx.device.cmd_bind_index_buffer(
                            cmd,
                            self.arena_ib.buffer,
                            0,
                            vk::IndexType::UINT32,
                        );
                        let push = MeshPushConstants {
                            origin_scale: [0.0; 4],
                            cascade_pad: [ci as u32, 0, 0, 0],
                        };
                        ctx.device.cmd_push_constants(
                            cmd,
                            self.pipeline_layout,
                            vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                            0,
                            bytemuck::bytes_of(&push),
                        );
                        ctx.device.cmd_draw_indexed_indirect(
                            cmd,
                            indirect_buf,
                            ind_offsets[ci],
                            sh_cmds[ci].len() as u32,
                            cmd_stride as u32,
                        );
                    }
                    // Mikro-voksel çimen/çiçek/çakıl CSM gölgesi (SPECIES_BOULDER)
                    if cam_pos.y <= 1650.0 {
                        const FLORA_FADE: [f32; FLORA_SPECIES_COUNT] = [
                            160.0, 160.0, 160.0, 160.0, 160.0, 160.0, 160.0, 160.0, 280.0, 120.0,
                            120.0,
                        ];
                        ctx.device.cmd_bind_pipeline(
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            self.flora_shadow_pipeline,
                        );
                        ctx.device.cmd_bind_vertex_buffers(
                            cmd,
                            0,
                            &[
                                self.flora_vertex_buffer.buffer,
                                self.flora_instance_buffer.buffer,
                            ],
                            &[0, 0],
                        );
                        ctx.device.cmd_bind_index_buffer(
                            cmd,
                            self.flora_index_buffer.buffer,
                            0,
                            vk::IndexType::UINT32,
                        );
                        let rel_anc = self.flora_anchor - cam_pos;
                        for sp in SPECIES_BUSH..FLORA_SPECIES_COUNT {
                            let cnt = self.flora_counts[sp];
                            if cnt == 0 {
                                continue;
                            }
                            let rng = self.flora_ranges[sp];
                            let push = MeshPushConstants {
                                origin_scale: [
                                    rel_anc.x as f32,
                                    rel_anc.y as f32,
                                    rel_anc.z as f32,
                                    FLORA_FADE[sp],
                                ],
                                cascade_pad: [ci as u32, 0, 0, 0],
                            };
                            ctx.device.cmd_push_constants(
                                cmd,
                                self.pipeline_layout,
                                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                                0,
                                bytemuck::bytes_of(&push),
                            );
                            ctx.device.cmd_draw_indexed(
                                cmd,
                                rng.index_count,
                                cnt,
                                rng.index_offset,
                                rng.vertex_offset,
                                self.flora_offsets[sp],
                            );
                        }
                    }
                    ctx.device.cmd_end_rendering(cmd);
                }
            }

            // ShadowMap -> DEPTH_STENCIL_READ_ONLY_OPTIMAL (fragment shader okusun)
            let shadow_to_read = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(
                    vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                        | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
                )
                .src_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                .old_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .new_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL)
                .image(self.shadow_map.image)
                .subresource_range(shadow_sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&shadow_to_read)),
            );
        }

        // 0.5 GPU Compute Frustum + Hi-Z Occlusion Culling (solid_cmds & water_cmds)
        if !frustum_frozen {
            self.hiz_cull.dispatch_cull(
                ctx,
                cmd,
                frame_slot,
                (ind_offsets[2] / cmd_stride) as u32,
                solid_cmds.len() as u32,
                (ind_offsets[3] / cmd_stride) as u32,
                water_cmds.len() as u32,
                indirect_buf,
            );
        }

        // 1. Color & Depth -> ATTACHMENT_OPTIMAL
        let init_barriers = [
            vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                .src_access_mask(vk::AccessFlags2::empty())
                .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .image(self.color_target.image)
                .subresource_range(color_sub),
            vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                .src_access_mask(vk::AccessFlags2::empty())
                .dst_stage_mask(vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS)
                .dst_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .image(self.depth_target.image)
                .subresource_range(depth_sub),
        ];

        let color_att = vk::RenderingAttachmentInfo::default()
            .image_view(self.color_target.view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue {
                color: vk::ClearColorValue {
                    float32: if wireframe {
                        [0.05, 0.06, 0.08, 1.0]
                    } else {
                        [0.52, 0.66, 0.80, 1.0]
                    },
                },
            });
        let depth_att = vk::RenderingAttachmentInfo::default()
            .image_view(self.depth_target.view)
            .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue {
                depth_stencil: vk::ClearDepthStencilValue {
                    depth: 1.0,
                    stencil: 0,
                },
            });

        let render_info = vk::RenderingInfo::default()
            .render_area(vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: ext,
            })
            .layer_count(1)
            .color_attachments(std::slice::from_ref(&color_att))
            .depth_attachment(&depth_att);

        let viewport = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: ext.width as f32,
            height: ext.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let scissor = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: ext,
        };

        unsafe {
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&init_barriers),
            );
            ctx.device.cmd_begin_rendering(cmd, &render_info);
            ctx.device.cmd_set_viewport(cmd, 0, &[viewport]);
            ctx.device.cmd_set_scissor(cmd, 0, &[scissor]);
            ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[frame_desc_set],
                &[],
            );

            // A) Gökyüzü + bulutlar (tel kafes modunda koyu zemin net kalsın diye atlanır)
            if !wireframe {
                ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.sky_pipeline,
                );
                let sky_push = MeshPushConstants::default();
                ctx.device.cmd_push_constants(
                    cmd,
                    self.pipeline_layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    bytemuck::bytes_of(&sky_push),
                );
                ctx.device.cmd_draw(cmd, 3, 1, 0, 0);
            }

            // B) Opak (veya F2 Tel Kafes) Tüm Statik + Dinamik Chunk'lar — TEK VB/IB + TEK Multi-Draw Indirect!
            if !solid_cmds.is_empty() {
                ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    if wireframe {
                        self.wireframe_pipeline
                    } else {
                        self.solid_pipeline
                    },
                );
                ctx.device
                    .cmd_bind_vertex_buffers(cmd, 0, &[self.arena_vb.buffer], &[0]);
                ctx.device.cmd_bind_index_buffer(
                    cmd,
                    self.arena_ib.buffer,
                    0,
                    vk::IndexType::UINT32,
                );
                ctx.device.cmd_draw_indexed_indirect(
                    cmd,
                    indirect_buf,
                    ind_offsets[2],
                    solid_cmds.len() as u32,
                    cmd_stride as u32,
                );
            }

            // B.5) GPU-Instanced Mikro-Voksel Çimen, Çiçek & Çakıl (0-50m tam, 50-160m seyreltme)
            if cam_pos.y <= 1650.0 && !wireframe {
                const FLORA_FADE: [f32; FLORA_SPECIES_COUNT] = [
                    160.0, 160.0, 160.0, 160.0, 160.0, 160.0, 160.0, 160.0, 280.0, 120.0, 120.0,
                ];
                ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.flora_pipeline,
                );
                ctx.device.cmd_bind_vertex_buffers(
                    cmd,
                    0,
                    &[
                        self.flora_vertex_buffer.buffer,
                        self.flora_instance_buffer.buffer,
                    ],
                    &[0, 0],
                );
                ctx.device.cmd_bind_index_buffer(
                    cmd,
                    self.flora_index_buffer.buffer,
                    0,
                    vk::IndexType::UINT32,
                );
                let rel_anc = self.flora_anchor - cam_pos;
                for sp in 0..FLORA_SPECIES_COUNT {
                    let cnt = self.flora_counts[sp];
                    if cnt == 0 {
                        continue;
                    }
                    let rng = self.flora_ranges[sp];
                    let push = MeshPushConstants {
                        origin_scale: [
                            rel_anc.x as f32,
                            rel_anc.y as f32,
                            rel_anc.z as f32,
                            FLORA_FADE[sp],
                        ],
                        cascade_pad: [0, 0, 0, 0],
                    };
                    ctx.device.cmd_push_constants(
                        cmd,
                        self.pipeline_layout,
                        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&push),
                    );
                    ctx.device.cmd_draw_indexed(
                        cmd,
                        rng.index_count,
                        cnt,
                        rng.index_offset,
                        rng.vertex_offset,
                        self.flora_offsets[sp],
                    );
                    stats.rendered_triangles += ((rng.index_count / 3) as u64) * (cnt as u64);
                }
            }

            // C) Yansımalı sakin su yüzeyi geçişi — TEK Multi-Draw Indirect çağrısı!
            if !water_cmds.is_empty() && !wireframe {
                ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.water_pipeline,
                );
                ctx.device
                    .cmd_bind_vertex_buffers(cmd, 0, &[self.arena_vb.buffer], &[0]);
                ctx.device.cmd_bind_index_buffer(
                    cmd,
                    self.arena_ib.buffer,
                    0,
                    vk::IndexType::UINT32,
                );
                ctx.device.cmd_draw_indexed_indirect(
                    cmd,
                    indirect_buf,
                    ind_offsets[3],
                    water_cmds.len() as u32,
                    cmd_stride as u32,
                );
            }

            // D) GPU Yağmur & Kar Parçacıkları (depth-test açık, depth-write kapalı)
            if !wireframe
                && (self.last_weather_params[0] > 0.02 || self.last_weather_params[1] > 0.02)
            {
                ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.weather_pipeline,
                );
                if self.last_weather_params[0] > 0.02 {
                    let rain_push = MeshPushConstants {
                        origin_scale: [0.0; 4],
                        cascade_pad: [0, 0, 0, 0],
                    };
                    ctx.device.cmd_push_constants(
                        cmd,
                        self.pipeline_layout,
                        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&rain_push),
                    );
                    ctx.device.cmd_draw(cmd, 6, 4096, 0, 0);
                }
                if self.last_weather_params[1] > 0.02 {
                    let snow_push = MeshPushConstants {
                        origin_scale: [0.0; 4],
                        cascade_pad: [1, 0, 0, 0],
                    };
                    ctx.device.cmd_push_constants(
                        cmd,
                        self.pipeline_layout,
                        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&snow_push),
                    );
                    ctx.device.cmd_draw(cmd, 6, 3072, 0, 0);
                }
            }

            ctx.device.cmd_end_rendering(cmd);

            // 1.5 DepthTarget -> DEPTH_STENCIL_READ_ONLY_OPTIMAL (hacimsel bulutlar derinliği okusun)
            let post_barriers = [
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(
                        vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                            | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
                    )
                    .src_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL)
                    .image(self.depth_target.image)
                    .subresource_range(depth_sub),
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .dst_access_mask(
                        vk::AccessFlags2::COLOR_ATTACHMENT_READ
                            | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    )
                    .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .image(self.color_target.image)
                    .subresource_range(color_sub),
            ];
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&post_barriers),
            );

            // 1.6 Sonraki kare için Hi-Z Max-Depth Mip Piramidi üret (COMPUTE)
            self.hiz_cull.dispatch_build_hiz(ctx, cmd);

            // 1.7 Compute Screen-Space Reflections (SSR) + SSGI
            if !wireframe {
                self.ssr_ssgi
                    .dispatch(ctx, cmd, frame_slot, self.color_target.image);
            }

            // Pass 2 (Yalnızca Renk, LOAD_OP_LOAD): Derinlik-duyarlı 3B Hacimsel Bulut Denizi + HUD
            let color_att_post = vk::RenderingAttachmentInfo::default()
                .image_view(self.color_target.view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::LOAD)
                .store_op(vk::AttachmentStoreOp::STORE);
            let post_ri = vk::RenderingInfo::default()
                .render_area(vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: ext,
                })
                .layer_count(1)
                .color_attachments(std::slice::from_ref(&color_att_post));
            ctx.device.cmd_begin_rendering(cmd, &post_ri);
            ctx.device.cmd_set_viewport(cmd, 0, &[viewport]);
            ctx.device.cmd_set_scissor(cmd, 0, &[scissor]);
            ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[frame_desc_set],
                &[],
            );

            // D) 3B Hacimsel Bulut Denizi (dağ zirveleri bulut katmanını gerçek derinlikle deler!)
            if cloud_mode > 0 && !wireframe {
                ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.cloud_pipeline,
                );
                let cloud_push = MeshPushConstants {
                    origin_scale: [cloud_mode as f32, 1450.0, 3050.0, 0.62],
                    cascade_pad: [0; 4],
                };
                ctx.device.cmd_push_constants(
                    cmd,
                    self.pipeline_layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    bytemuck::bytes_of(&cloud_push),
                );
                ctx.device.cmd_draw(cmd, 3, 1, 0, 0);
            }

            ctx.device.cmd_end_rendering(cmd);

            // 2.5 Hafif Compute HDR Bloom (HUD'dan önce -> HUD jilet gibi keskin kalır!)
            if !wireframe {
                self.bloom.dispatch(ctx, cmd, self.color_target.image);
            }

            // Pass 2B: Debug HUD + Nişangah (veya ESC Ayarlar Menüsü)
            ctx.device.cmd_begin_rendering(cmd, &post_ri);
            ctx.device.cmd_set_viewport(cmd, 0, &[viewport]);
            ctx.device.cmd_set_scissor(cmd, 0, &[scissor]);
            ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[frame_desc_set],
                &[],
            );

            // E) Debug HUD + Nişangah (veya ESC Ayarlar Menüsü)
            ctx.device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.hud_pipeline);
            let hud_push = MeshPushConstants {
                origin_scale: [1.0, if menu_open { 1.0 } else { 0.0 }, 0.0, 0.0],
                cascade_pad: [0; 4],
            };
            ctx.device.cmd_push_constants(
                cmd,
                self.pipeline_layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                bytemuck::bytes_of(&hud_push),
            );
            ctx.device.cmd_draw(cmd, 3, 1, 0, 0);

            ctx.device.cmd_end_rendering(cmd);

            // 2. ColorTarget -> TRANSFER_SRC, Swapchain -> TRANSFER_DST
            let blit_barriers = [
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_READ)
                    .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                    .image(self.color_target.image)
                    .subresource_range(color_sub),
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                    .src_access_mask(vk::AccessFlags2::empty())
                    .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .image(swapchain_image)
                    .subresource_range(color_sub),
            ];
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&blit_barriers),
            );

            let sw_ext = ctx.swapchain.extent;
            let blit = vk::ImageBlit::default()
                .src_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .src_offsets([
                    vk::Offset3D { x: 0, y: 0, z: 0 },
                    vk::Offset3D {
                        x: ext.width as i32,
                        y: ext.height as i32,
                        z: 1,
                    },
                ])
                .dst_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .dst_offsets([
                    vk::Offset3D { x: 0, y: 0, z: 0 },
                    vk::Offset3D {
                        x: sw_ext.width as i32,
                        y: sw_ext.height as i32,
                        z: 1,
                    },
                ]);
            ctx.device.cmd_blit_image(
                cmd,
                self.color_target.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                swapchain_image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[blit],
                vk::Filter::LINEAR,
            );

            // 3. Swapchain -> PRESENT_SRC_KHR
            let to_present = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::BOTTOM_OF_PIPE)
                .dst_access_mask(vk::AccessFlags2::empty())
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
                .image(swapchain_image)
                .subresource_range(color_sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&to_present)),
            );
        }

        stats
    }

    /// Otomatik ekran görüntüsü doğrulaması için son çizilen renk görüntüsünü CPU'ya okur.
    pub fn readback_rgba(&self, ctx: &VulkanContext) -> Result<(u32, u32, Vec<u8>), String> {
        let width = self.color_target.extent.width;
        let height = self.color_target.extent.height;
        let byte_len = (width as u64) * (height as u64) * 4;
        let mut staging = GpuBuf::create(
            ctx,
            byte_len,
            vk::BufferUsageFlags::TRANSFER_DST,
            MemoryLocation::GpuToCpu,
            "mesh_readback_staging",
        )?;
        let copy = vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            })
            .image_extent(vk::Extent3D {
                width,
                height,
                depth: 1,
            });
        ctx.execute_immediate(|cmd| unsafe {
            ctx.device.cmd_copy_image_to_buffer(
                cmd,
                self.color_target.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                staging.buffer,
                &[copy],
            );
        })?;
        let pixels = staging
            .allocation
            .as_ref()
            .and_then(|a| a.mapped_slice())
            .ok_or_else(|| "Readback tamponu eslenemedi".to_string())?[..byte_len as usize]
            .to_vec();
        staging.destroy(ctx);
        Ok((width, height, pixels))
    }

    pub fn destroy(&mut self, ctx: &VulkanContext) {
        if self.destroyed {
            return;
        }
        self.destroyed = true;
        unsafe {
            let _ = ctx.device.device_wait_idle();
            ctx.device.destroy_pipeline(self.shadow_pipeline, None);
            ctx.device.destroy_pipeline(self.flora_shadow_pipeline, None);
            ctx.device.destroy_pipeline(self.sky_pipeline, None);
            ctx.device.destroy_pipeline(self.solid_pipeline, None);
            ctx.device.destroy_pipeline(self.flora_pipeline, None);
            ctx.device.destroy_pipeline(self.weather_pipeline, None);
            ctx.device.destroy_pipeline(self.wireframe_pipeline, None);
            ctx.device.destroy_pipeline(self.water_pipeline, None);
            ctx.device.destroy_pipeline(self.cloud_pipeline, None);
            ctx.device.destroy_pipeline(self.hud_pipeline, None);
            ctx.device.destroy_sampler(self.depth_sampler, None);
            ctx.device
                .destroy_pipeline_layout(self.pipeline_layout, None);
            ctx.device
                .destroy_descriptor_pool(self.descriptor_pool, None);
            ctx.device
                .destroy_descriptor_set_layout(self.descriptor_set_layout, None);
        }
        self.color_target.destroy(ctx);
        self.depth_target.destroy(ctx);
        self.hiz_cull.destroy(ctx);
        self.bloom.destroy(ctx);
        self.ssr_ssgi.destroy(ctx);
        self.shadow_map.destroy(ctx);
        for ubo in &mut self.scene_ubos {
            ubo.destroy(ctx);
        }
        self.hud_buffer.destroy(ctx);
        self.planet_atlas_buffer.destroy(ctx);
        self.arena_vb.destroy(ctx);
        self.arena_ib.destroy(ctx);
        for b in &mut self.staging_buffers {
            b.destroy(ctx);
        }
        for b in &mut self.chunk_meta_ssbos {
            b.destroy(ctx);
        }
        for b in &mut self.indirect_buffers {
            b.destroy(ctx);
        }
        self.flora_vertex_buffer.destroy(ctx);
        self.flora_index_buffer.destroy(ctx);
        self.flora_instance_buffer.destroy(ctx);
        self.dynamic_chunks.clear();
        for q in &mut self.retired_vb_slices {
            q.clear();
        }
        for q in &mut self.retired_ib_slices {
            q.clear();
        }
    }
}
