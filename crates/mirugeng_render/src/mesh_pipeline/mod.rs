//! Vulkan 1.3 Dynamic Rendering Greedy-Meshed Micro-Voxel Grafik Hattı.
//!
//! Alt modüller:
//! - [`culling`]: 6-düzlem Frustum Culling, chunk çizim kayıtları ve istatistikler
//! - [`gpu_resources`]: `GpuBuf`, `RenderTargetImage`, `ShadowMapArray` ve dinamik chunk tamponları
//! - [`pipelines`]: SPIR-V yükleyici, CSM gölge hattı ve grafik pipeline kurucuları

mod arena;
mod cull_hiz;
mod culling;
mod gpu_resources;
mod pipelines;
mod post_process;
mod render_pass;
mod scene_pass;
mod shadow_pass;
mod upload;
mod voxel_gi;

pub use voxel_gi::{GI_CELL_M, GI_DIM_XZ, GI_DIM_Y, GI_VOXEL_COUNT};

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use ash::vk;
use bytemuck::{Pod, Zeroable};
use glam::DVec3;
use gpu_allocator::MemoryLocation;

use crate::block_textures::BlockTextureArray;
use crate::context::{VulkanContext, FRAMES_IN_FLIGHT};
use crate::flora::{
    build_flora_mesh_atlas, FloraInstance, FloraMeshRange, FLORA_SPECIES_COUNT, SPECIES_OBJ_BASE,
};
use crate::hud::HUD_BYTES;

use arena::{
    ArenaDynamicChunk, ArenaSlice, FreeListArena, GpuChunkMeta, PendingDmaBlob, ARENA_INDEX_CAP,
    ARENA_VERTEX_CAP, MAX_MDI_DRAWS, STAGING_RING_BYTES,
};
use cull_hiz::HizCullResources;
pub use culling::{ChunkDrawRecord, DynamicChunkUpload, MeshFrameStats};
use gpu_resources::{GpuBuf, RenderTargetImage, ShadowMapArray};
use pipelines::{
    build_flora_pipeline, build_flora_shadow_pipeline, build_graphics_pipeline,
    build_graphics_pipeline_ext, build_shadow_pipeline, build_weather_pipeline, create_shader_module,
};
use post_process::PostProcessResources;

/// Maksimum GPU-Instanced bitki/ağaç/çimen örneği (65,536 × 32 B = 2.0 MB).
pub const MAX_FLORA_INSTANCES: usize = 131_072;
/// Eşzamanlı dinamik nokta ışık (Point Light) kapasitesi (`SceneUBO` içinde kamera-göreli).
pub const MAX_POINT_LIGHTS: usize = 32;

/// Ayarlar > BULUT / DEBUG sekmesinden canlı yönetilebilen render/bulut parametreleri.
#[derive(Clone, Copy, Debug)]
pub struct RenderDebugConfig {
    pub cloud_min_y: f32,
    pub cloud_max_y: f32,
    pub cloud_coverage: f32,
    pub hiz_cull_enabled: bool,
    pub cirrus_enabled: bool,
    pub trees_enabled: bool,
    pub plants_enabled: bool,
    pub props_enabled: bool,
    pub creatures_enabled: bool,
    pub water_enabled: bool,
    pub suppress_weather_particles: bool,
}

impl Default for RenderDebugConfig {
    fn default() -> Self {
        Self {
            cloud_min_y: 335.0,
            cloud_max_y: 520.0,
            cloud_coverage: 0.56,
            hiz_cull_enabled: true,
            cirrus_enabled: true,
            trees_enabled: true,
            plants_enabled: true,
            props_enabled: true,
            creatures_enabled: true,
            water_enabled: true,
            suppress_weather_particles: false,
        }
    }
}

impl RenderDebugConfig {
    /// Verilen flora/varlık türünün aktif debug anahtarlarına göre çizilip çizilmeyeceğini döndürür.
    #[inline]
    pub fn species_visible(&self, sp: usize) -> bool {
        use crate::flora::{
            SPECIES_BIRD, SPECIES_BOULDER, SPECIES_BUSH, SPECIES_BUTTERFLY, SPECIES_CACTUS,
            SPECIES_CORAL, SPECIES_CREATURE_BASE, SPECIES_DEER, SPECIES_DISTANT_PINE,
            SPECIES_DISTANT_TREE, SPECIES_DUCK, SPECIES_FIREFLY, SPECIES_FISH, SPECIES_FLOWER,
            SPECIES_FOX, SPECIES_GRASS, SPECIES_JUNGLE, SPECIES_KELP, SPECIES_LILYPAD,
            SPECIES_OAK, SPECIES_OBJ_BASE, SPECIES_PINE, SPECIES_PROP_BASE, SPECIES_RABBIT,
            SPECIES_TREE_BASE, SPECIES_TULIP_CLUSTER, SPECIES_VM_BASE,
        };
        if sp >= SPECIES_VM_BASE || (SPECIES_OBJ_BASE..SPECIES_CREATURE_BASE).contains(&sp) {
            return true;
        }
        if (SPECIES_TREE_BASE..SPECIES_PROP_BASE).contains(&sp)
            || matches!(
                sp,
                SPECIES_PINE | SPECIES_OAK | SPECIES_DISTANT_TREE | SPECIES_DISTANT_PINE
            )
        {
            return self.trees_enabled;
        }
        if (SPECIES_PROP_BASE..SPECIES_OBJ_BASE).contains(&sp) || sp == SPECIES_BOULDER {
            return self.props_enabled;
        }
        if matches!(
            sp,
            SPECIES_BIRD
                | SPECIES_FISH
                | SPECIES_FIREFLY
                | SPECIES_JUNGLE
                | SPECIES_CACTUS
                | SPECIES_BUTTERFLY
                | SPECIES_RABBIT
                | SPECIES_FOX
                | SPECIES_DUCK
                | SPECIES_DEER
        ) {
            return self.creatures_enabled;
        }
        if matches!(
            sp,
            SPECIES_GRASS
                | SPECIES_FLOWER
                | SPECIES_BUSH
                | SPECIES_KELP
                | SPECIES_CORAL
                | SPECIES_LILYPAD
                | SPECIES_TULIP_CLUSTER
        ) {
            return self.plants_enabled;
        }
        true
    }
}

/// Gölge haritası çözünürlüğü (1536×1536 × 2 kademe, donanımsal PCF, 18 MB VRAM — 2048'e göre %44 daha hızlı).
pub const SHADOW_MAP_RES: u32 = 1536;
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
    /// `x`: aktif dinamik nokta ışık sayısı (`0..=32`), `yzw`: reserved
    pub point_light_meta: [f32; 4],
    /// `xyz`: kamera-göreli ışık konumu (m), `w`: etki yarıçapı (m)
    pub point_lights_pos_rad: [[f32; 4]; MAX_POINT_LIGHTS],
    /// `rgb`: lineer ışık rengi, `w`: parlaklık şiddeti
    pub point_lights_col_int: [[f32; 4]; MAX_POINT_LIGHTS],
    /// 6-yönlü duvar/engel mesafeleri (m): `xyz = (+X, +Y, +Z)`, `w = -X`
    pub point_lights_occ_a: [[f32; 4]; MAX_POINT_LIGHTS],
    /// 6-yönlü duvar/engel mesafeleri (m): `x = -Y`, `y = -Z`, `zw = 0`
    pub point_lights_occ_b: [[f32; 4]; MAX_POINT_LIGHTS],
    /// `x`: cloud_mode (`0..=3`), `y`: cloud_min_y (m), `z`: cloud_max_y (m), `w`: cloud_coverage (`0.10..0.95`)
    pub cloud_params: [f32; 4],
    /// `xyz`: 3B GI hacminin dünya-uzayı başlangıç köşesi (m), `w`: hücre boyutu (`GI_CELL_M`, 0 = kapalı)
    pub gi_origin_cell: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(super) struct MeshPushConstants {
    pub(super) origin_scale: [f32; 4],
    /// `[0]`: shadow cascade idx, `[1]`: LOD dither fade (`0` = opak hızlı yol, alt 16 bit = fade, bit 16 = fade-out), `[2..3]`: 0
    pub(super) cascade_pad: [u32; 4],
}

#[derive(Clone, Copy, Debug)]
pub(super) struct FloraSpatialCell {
    pub(super) first_instance: u32,
    pub(super) instance_count: u32,
    /// `flora_anchor`'a göre yerel AABB sınırları (ağaç/bitki yarıçap+boy payı dahil).
    pub(super) aabb_min: [f32; 3],
    pub(super) aabb_max: [f32; 3],
}

pub struct VoxelMeshPipeline {
    color_target: RenderTargetImage,
    water_refract_target: RenderTargetImage,
    water_refract_sampler: vk::Sampler,
    planar_refl_color: RenderTargetImage,
    planar_refl_depth: RenderTargetImage,
    depth_target: RenderTargetImage,
    depth_sampler: vk::Sampler,
    shadow_map: ShadowMapArray,
    block_textures: BlockTextureArray,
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
    flora_instance_buffers: [GpuBuf; FRAMES_IN_FLIGHT],
    flora_packed_cpu: Vec<FloraInstance>,
    flora_static_len: usize,
    flora_slot_dirty: [bool; FRAMES_IN_FLIGHT],
    flora_dyn_dirty: [bool; FRAMES_IN_FLIGHT],
    flora_ranges: [FloraMeshRange; FLORA_SPECIES_COUNT],
    flora_offsets: [u32; FLORA_SPECIES_COUNT],
    flora_counts: [u32; FLORA_SPECIES_COUNT],
    flora_static_cells: [Vec<FloraSpatialCell>; SPECIES_OBJ_BASE],
    flora_anchor: DVec3,
    chunks: Vec<ChunkDrawRecord>,
    static_index_by_key: HashMap<(u8, i32, i32, i32), usize>,
    dynamic_chunks: HashMap<(u8, i32, i32, i32), ArenaDynamicChunk>,
    /// Şu an sağ tıkla tutulan fiziksel bloğun GPU alt-chunk anahtarları (ince yanıp sönen dış silüet için).
    held_chunk_keys: HashSet<(u8, i32, i32, i32)>,
    /// İmleçle (raycast) bakılan fiziksel bloğun GPU alt-chunk anahtarları (ince dış silüet vurgusu için).
    hovered_chunk_keys: HashSet<(u8, i32, i32, i32)>,
    /// Dinamik fiziksel blokların aşınma sonrası sabit doku ofseti (`[sx, sy, sz]` voksel cinsinden).
    dynamic_tex_shifts: HashMap<(u8, i32, i32, i32), [u16; 3]>,
    /// Dinamik fiziksel blokların 3B dönüş quaternion'ı ve ağırlık merkezi pivotu (`rot_quat`, `pivot_local`).
    dynamic_rotations: HashMap<(u8, i32, i32, i32), ([f32; 4], [f32; 3])>,
    retired_vb_slices: [Vec<ArenaSlice>; FRAMES_IN_FLIGHT],
    retired_ib_slices: [Vec<ArenaSlice>; FRAMES_IN_FLIGHT],
    last_fade_instant: Instant,
    chunk_flash: HashMap<(u8, i32, i32, i32), f32>,
    lod_fade_parents: HashMap<(u8, i32, i32, i32), f32>,
    prev_covered_parents: HashSet<(u8, i32, i32, i32)>,
    last_cam_y: f32,
    last_sun_y: f32,
    last_cam_depth: f32,
    last_time: f32,
    last_sun_screen: [f32; 4],
    last_weather_params: [f32; 4],
    last_ambient_params: [f32; 4],
    lod0_upload_gen: u64,
    descriptor_set_layout: vk::DescriptorSetLayout,
    descriptor_pool: vk::DescriptorPool,
    descriptor_sets: [vk::DescriptorSet; FRAMES_IN_FLIGHT],
    pipeline_layout: vk::PipelineLayout,
    shadow_pipeline: vk::Pipeline,
    flora_shadow_pipeline: vk::Pipeline,
    sky_pipeline: vk::Pipeline,
    solid_pipeline: vk::Pipeline,
    depth_prepass_pipeline: vk::Pipeline,
    flora_pipeline: vk::Pipeline,
    weather_pipeline: vk::Pipeline,
    wireframe_pipeline: vk::Pipeline,
    water_pipeline: vk::Pipeline,
    planar_refl_voxel_pipeline: vk::Pipeline,
    planar_refl_flora_pipeline: vk::Pipeline,
    cloud_pipeline: vk::Pipeline,
    gtao_pipeline: vk::Pipeline,
    hud_pipeline: vk::Pipeline,
    post_process: PostProcessResources,
    hiz_cull: HizCullResources,
    voxel_gi: voxel_gi::VoxelGiVolume,
    timestamp_pool: vk::QueryPool,
    timestamp_period_ns: f32,
    timestamp_written: [bool; FRAMES_IN_FLIGHT],
    last_gpu_ms: [f32; 8],
    debug_cfg: RenderDebugConfig,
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
        let color_format = vk::Format::R16G16B16A16_SFLOAT;
        let ldr_format = vk::Format::R8G8B8A8_UNORM;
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
        let water_refract_target = RenderTargetImage::create(
            ctx,
            ext,
            color_format,
            vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_water_refract_target",
        )?;
        let water_refract_sampler = unsafe {
            ctx.device
                .create_sampler(
                    &vk::SamplerCreateInfo::default()
                        .mag_filter(vk::Filter::LINEAR)
                        .min_filter(vk::Filter::LINEAR)
                        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .compare_enable(false),
                    None,
                )
                .map_err(|e| format!("Water refract sampler hatasi: {e}"))?
        };
        let refl_ext = vk::Extent2D {
            width: (ext.width / 4).max(1),
            height: (ext.height / 4).max(1),
        };
        let planar_refl_color = RenderTargetImage::create(
            ctx,
            refl_ext,
            color_format,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_planar_refl_color",
        )?;
        let planar_refl_depth = RenderTargetImage::create(
            ctx,
            refl_ext,
            depth_format,
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
            vk::ImageAspectFlags::DEPTH,
            "mesh_planar_refl_depth",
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
        let block_textures = BlockTextureArray::create(ctx)?;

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
            (MAX_MDI_DRAWS * 6 * std::mem::size_of::<vk::DrawIndexedIndirectCommand>()) as u64;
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

        // Descriptor Set Layout (0: SceneUBO, 1: HudOverlay SSBO, 2: ShadowMap, 3: DepthTex, 4: PlanetAtlas SSBO, 5: ChunkMeta SSBO, 6: BlockTextures 2DArray, 7: WaterRefractSceneColor)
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
            vk::DescriptorSetLayoutBinding::default()
                .binding(6)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(7)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(8)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(9)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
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
                .descriptor_count(6 * FRAMES_IN_FLIGHT as u32),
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
        let block_tex_img_info = vk::DescriptorImageInfo::default()
            .sampler(block_textures.sampler)
            .image_view(block_textures.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        let refract_img_info = vk::DescriptorImageInfo::default()
            .sampler(water_refract_sampler)
            .image_view(water_refract_target.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        let planar_refl_img_info = vk::DescriptorImageInfo::default()
            .sampler(water_refract_sampler)
            .image_view(planar_refl_color.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        let voxel_gi = voxel_gi::VoxelGiVolume::new(ctx)?;
        let gi_img_info = voxel_gi.descriptor_image_info();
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
                vk::WriteDescriptorSet::default()
                    .dst_set(descriptor_sets[fi])
                    .dst_binding(6)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&block_tex_img_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(descriptor_sets[fi])
                    .dst_binding(7)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&refract_img_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(descriptor_sets[fi])
                    .dst_binding(8)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&planar_refl_img_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(descriptor_sets[fi])
                    .dst_binding(9)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&gi_img_info)),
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
        let water_fs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/water_mesh.frag.spv")),
        )?;
        let sky_vs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/sky_hud.vert.spv")),
        )?;
        let sky_fs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/sky.frag.spv")),
        )?;
        let hud_fs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/hud.frag.spv")),
        )?;
        let cloud_fs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/volumetric_clouds.frag.spv")),
        )?;
        let gtao_fs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/gtao.frag.spv")),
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
        let planar_refl_voxel_vs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/planar_refl_voxel.vert.spv")),
        )?;
        let planar_refl_flora_vs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/planar_refl_flora.vert.spv")),
        )?;
        let planar_refl_fs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/planar_refl.frag.spv")),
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
        let planar_refl_voxel_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            planar_refl_voxel_vs,
            planar_refl_fs,
            color_format,
            depth_format,
            true,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::FRONT,
            true,
            true,
            false,
        )?;
        let planar_refl_flora_pipeline = build_flora_pipeline(
            ctx,
            pipeline_layout,
            planar_refl_flora_vs,
            planar_refl_fs,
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
        let flora_inst_bytes = (MAX_FLORA_INSTANCES * std::mem::size_of::<FloraInstance>()) as u64;
        let flora_instance_buffers = [
            GpuBuf::create(
                ctx,
                flora_inst_bytes,
                vk::BufferUsageFlags::VERTEX_BUFFER,
                MemoryLocation::CpuToGpu,
                "flora_inst_0",
            )?,
            GpuBuf::create(
                ctx,
                flora_inst_bytes,
                vk::BufferUsageFlags::VERTEX_BUFFER,
                MemoryLocation::CpuToGpu,
                "flora_inst_1",
            )?,
        ];

        let solid_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            mesh_vs,
            mesh_fs,
            color_format,
            depth_format,
            true,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::BACK,
            true,
            true,
            false,
        )?;
        let depth_prepass_pipeline = build_graphics_pipeline_ext(
            ctx,
            pipeline_layout,
            mesh_vs,
            mesh_fs,
            color_format,
            depth_format,
            true,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::BACK,
            true,
            true,
            false,
            false,
            None,
        )?;
        let wireframe_pipeline = build_graphics_pipeline_ext(
            ctx,
            pipeline_layout,
            mesh_vs,
            mesh_fs,
            color_format,
            depth_format,
            true,
            vk::PolygonMode::LINE,
            vk::CullModeFlags::BACK,
            true,
            false,
            false,
            true,
            Some((-1.5, -1.5)),
        )?;
        let water_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            mesh_vs,
            water_fs,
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
            true,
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
            false,
        )?;
        let gtao_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            sky_vs,
            gtao_fs,
            vk::Format::R16G16_SFLOAT,
            vk::Format::UNDEFINED,
            false,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::NONE,
            false,
            false,
            false,
        )?;
        let hud_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            sky_vs,
            hud_fs,
            ldr_format,
            vk::Format::UNDEFINED,
            false,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::NONE,
            false,
            false,
            true,
        )?;
        let post_process = PostProcessResources::create(
            ctx,
            ext,
            color_target.view,
            depth_target.view,
            depth_sampler,
            sky_vs,
        )?;

        unsafe {
            ctx.device.destroy_shader_module(shadow_vs, None);
            ctx.device.destroy_shader_module(mesh_vs, None);
            ctx.device.destroy_shader_module(mesh_fs, None);
            ctx.device.destroy_shader_module(water_fs, None);
            ctx.device.destroy_shader_module(sky_vs, None);
            ctx.device.destroy_shader_module(sky_fs, None);
            ctx.device.destroy_shader_module(hud_fs, None);
            ctx.device.destroy_shader_module(cloud_fs, None);
            ctx.device.destroy_shader_module(gtao_fs, None);
            ctx.device.destroy_shader_module(flora_vs, None);
            ctx.device.destroy_shader_module(flora_fs, None);
            ctx.device.destroy_shader_module(flora_shadow_vs, None);
            ctx.device.destroy_shader_module(weather_vs, None);
            ctx.device.destroy_shader_module(weather_fs, None);
            ctx.device.destroy_shader_module(planar_refl_voxel_vs, None);
            ctx.device.destroy_shader_module(planar_refl_flora_vs, None);
            ctx.device.destroy_shader_module(planar_refl_fs, None);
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
        let props = unsafe {
            ctx.instance
                .get_physical_device_properties(ctx.physical_device)
        };
        let timestamp_period_ns = props.limits.timestamp_period;
        let timestamp_pool = if timestamp_period_ns > 0.0 {
            unsafe {
                ctx.device
                    .create_query_pool(
                        &vk::QueryPoolCreateInfo::default()
                            .query_type(vk::QueryType::TIMESTAMP)
                            .query_count((10 * FRAMES_IN_FLIGHT) as u32),
                        None,
                    )
                    .unwrap_or(vk::QueryPool::null())
            }
        } else {
            vk::QueryPool::null()
        };

        Ok(Self {
            color_target,
            water_refract_target,
            water_refract_sampler,
            planar_refl_color,
            planar_refl_depth,
            depth_target,
            depth_sampler,
            shadow_map,
            block_textures,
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
            flora_instance_buffers,
            flora_packed_cpu: Vec::with_capacity(MAX_FLORA_INSTANCES),
            flora_static_len: 0,
            flora_slot_dirty: [false; FRAMES_IN_FLIGHT],
            flora_dyn_dirty: [false; FRAMES_IN_FLIGHT],
            flora_ranges,
            flora_offsets: [0; FLORA_SPECIES_COUNT],
            flora_counts: [0; FLORA_SPECIES_COUNT],
            flora_static_cells: std::array::from_fn(|_| Vec::new()),
            flora_anchor: DVec3::ZERO,
            chunks,
            static_index_by_key,
            dynamic_chunks: HashMap::new(),
            held_chunk_keys: HashSet::new(),
            hovered_chunk_keys: HashSet::new(),
            dynamic_tex_shifts: HashMap::new(),
            dynamic_rotations: HashMap::new(),
            retired_vb_slices: std::array::from_fn(|_| Vec::new()),
            retired_ib_slices: std::array::from_fn(|_| Vec::new()),
            last_fade_instant: Instant::now(),
            chunk_flash: HashMap::new(),
            lod_fade_parents: HashMap::new(),
            prev_covered_parents: HashSet::new(),
            last_cam_y: 0.0,
            last_sun_y: 0.4,
            last_cam_depth: 0.0,
            last_time: 0.0,
            last_sun_screen: [0.5, 0.2, 0.0, 1.0],
            last_weather_params: [0.0; 4],
            last_ambient_params: [0.0; 4],
            lod0_upload_gen: 0,
            descriptor_set_layout,
            descriptor_pool,
            descriptor_sets,
            pipeline_layout,
            shadow_pipeline,
            flora_shadow_pipeline,
            sky_pipeline,
            solid_pipeline,
            depth_prepass_pipeline,
            flora_pipeline,
            weather_pipeline,
            wireframe_pipeline,
            water_pipeline,
            planar_refl_voxel_pipeline,
            planar_refl_flora_pipeline,
            cloud_pipeline,
            gtao_pipeline,
            hud_pipeline,
            post_process,
            hiz_cull,
            voxel_gi,
            timestamp_pool,
            timestamp_period_ns,
            timestamp_written: [false; FRAMES_IN_FLIGHT],
            last_gpu_ms: [0.0; 8],
            debug_cfg: RenderDebugConfig::default(),
            destroyed: false,
        })
    }

    pub fn set_debug_config(&mut self, cfg: RenderDebugConfig) {
        self.debug_cfg = cfg;
    }


    /// Akışla yüklenen `LOD 0` chunk sayacı (yeni yakın chunk geldiğinde flora tazelemek için).
    pub fn lod0_upload_gen(&self) -> u64 {
        self.lod0_upload_gen
    }

    /// Açık/ormanlık biyomlar için rüzgarla süzülen ortam parçacık parametrelerini günceller.
    pub fn set_ambient_weather(&mut self, params: [f32; 4]) {
        self.last_ambient_params = params;
    }

    /// 3B Voksel GI doluluk ızgarasını GPU'ya yükler ve bir sonraki karede compute ışık yayılımını tetikler.
    pub fn upload_gi_occupancy(&mut self, origin_m: [f32; 3], occ_bytes: &[u8]) {
        self.voxel_gi.upload_occupancy(origin_m, occ_bytes);
    }

    /// Güneş açısı belirgin değiştiğinde GI yayılımını yeniden çalıştırır.
    pub fn mark_gi_sun_dirty(&mut self) {
        self.voxel_gi.mark_sun_dirty();
    }

    /// Otomatik ekran görüntüsü doğrulaması için son LDR renk görüntüsünü CPU'ya okur.
    pub fn readback_rgba(&self, ctx: &VulkanContext) -> Result<(u32, u32, Vec<u8>), String> {
        let width = self.post_process.post_target.extent.width;
        let height = self.post_process.post_target.extent.height;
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
                self.post_process.post_target.image,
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
            ctx.device.destroy_pipeline(self.depth_prepass_pipeline, None);
            ctx.device.destroy_pipeline(self.flora_pipeline, None);
            ctx.device.destroy_pipeline(self.weather_pipeline, None);
            ctx.device.destroy_pipeline(self.wireframe_pipeline, None);
            ctx.device.destroy_pipeline(self.water_pipeline, None);
            ctx.device
                .destroy_pipeline(self.planar_refl_voxel_pipeline, None);
            ctx.device
                .destroy_pipeline(self.planar_refl_flora_pipeline, None);
            ctx.device.destroy_pipeline(self.cloud_pipeline, None);
            ctx.device.destroy_pipeline(self.gtao_pipeline, None);
            ctx.device.destroy_pipeline(self.hud_pipeline, None);
            ctx.device.destroy_sampler(self.depth_sampler, None);
            ctx.device.destroy_sampler(self.water_refract_sampler, None);
            ctx.device
                .destroy_pipeline_layout(self.pipeline_layout, None);
            ctx.device
                .destroy_descriptor_pool(self.descriptor_pool, None);
            if self.timestamp_pool != vk::QueryPool::null() {
                ctx.device.destroy_query_pool(self.timestamp_pool, None);
            }
            ctx.device
                .destroy_descriptor_set_layout(self.descriptor_set_layout, None);
        }
        self.color_target.destroy(ctx);
        self.water_refract_target.destroy(ctx);
        self.planar_refl_color.destroy(ctx);
        self.planar_refl_depth.destroy(ctx);
        self.depth_target.destroy(ctx);
        self.post_process.destroy(ctx);
        self.hiz_cull.destroy(ctx);
        self.voxel_gi.destroy(ctx);
        self.shadow_map.destroy(ctx);
        self.block_textures.destroy(ctx);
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
        for b in &mut self.flora_instance_buffers {
            b.destroy(ctx);
        }
        self.dynamic_chunks.clear();
        self.held_chunk_keys.clear();
        self.hovered_chunk_keys.clear();
        self.dynamic_tex_shifts.clear();
        self.dynamic_rotations.clear();
        for q in &mut self.retired_vb_slices {
            q.clear();
        }
        for q in &mut self.retired_ib_slices {
            q.clear();
        }
    }
}
