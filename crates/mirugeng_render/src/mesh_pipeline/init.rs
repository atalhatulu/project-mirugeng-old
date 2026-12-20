//! `VoxelMeshPipeline::new` — Vulkan 1.3 kaynak, descriptor, pipeline ve alt sistem kurulumu.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use ash::vk;
use glam::DVec3;
use gpu_allocator::MemoryLocation;

use crate::context::{VulkanContext, FRAMES_IN_FLIGHT};
use crate::flora::{build_flora_mesh_atlas, FloraInstance, FLORA_SPECIES_COUNT};
use crate::hud::HUD_BYTES;

use super::arena::{
    FreeListArena, GpuChunkMeta, ARENA_INDEX_CAP, ARENA_VERTEX_CAP, MAX_MDI_DRAWS,
    STAGING_RING_BYTES,
};
use super::cull_hiz::HizCullResources;
use super::culling::ChunkDrawRecord;
use super::env_cube;
use super::gpu_resources::{GpuBuf, RenderTargetImage, ShadowMapArray};
use super::path_tracer;
use super::pipelines::{
    build_flora_pipeline, build_flora_shadow_pipeline, build_graphics_pipeline,
    build_graphics_pipeline_ext, build_shadow_pipeline, build_weather_pipeline, create_shader_module,
};
use super::post_process::PostProcessResources;
use super::volumetric_fog;
use super::voxel_gi;
use super::voxel_rt;
use super::{
    MeshPushConstants, MeshSceneUniforms, RenderDebugConfig, VoxelMeshPipeline,
    MAX_FLORA_INSTANCES, SHADOW_MAP_RES,
};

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
            width: ext.width.max(1),
            height: ext.height.max(1),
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
        let mirror_ubos = [
            GpuBuf::create(
                ctx,
                std::mem::size_of::<MeshSceneUniforms>() as u64,
                vk::BufferUsageFlags::UNIFORM_BUFFER,
                MemoryLocation::CpuToGpu,
                "mesh_mirror_ubo_0",
            )?,
            GpuBuf::create(
                ctx,
                std::mem::size_of::<MeshSceneUniforms>() as u64,
                vk::BufferUsageFlags::UNIFORM_BUFFER,
                MemoryLocation::CpuToGpu,
                "mesh_mirror_ubo_1",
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

        // Descriptor Set Layout (0: SceneUBO, 1: HudOverlay SSBO, 2: ShadowMap, 3: DepthTex, 5: ChunkMeta SSBO, 6: BlockTextures 2DArray, 7: WaterRefractSceneColor)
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
                .binding(5)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::VERTEX),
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
            vk::DescriptorSetLayoutBinding::default()
                .binding(10)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(11)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(12)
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
                .descriptor_count(3 * FRAMES_IN_FLIGHT as u32),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(15 * FRAMES_IN_FLIGHT as u32),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(21 * FRAMES_IN_FLIGHT as u32),
        ];
        let pool_info = vk::DescriptorPoolCreateInfo::default()
            .max_sets(3 * FRAMES_IN_FLIGHT as u32)
            .pool_sizes(&pool_sizes);
        let descriptor_pool = unsafe {
            ctx.device
                .create_descriptor_pool(&pool_info, None)
                .map_err(|e| format!("Mesh DescriptorPool hatasi: {e}"))?
        };
        let alloc_layouts = [descriptor_set_layout; 3 * FRAMES_IN_FLIGHT];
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
        let mirror_desc_sets = [alloc_sets[2], alloc_sets[3]];
        let env_cube_desc_sets = [alloc_sets[4], alloc_sets[5]];
        let set_layouts = [descriptor_set_layout];

        let hud_info = vk::DescriptorBufferInfo::default()
            .buffer(hud_buffer.buffer)
            .offset(0)
            .range(hud_buffer.size);
        let shadow_img_info = vk::DescriptorImageInfo::default()
            .sampler(shadow_map.sampler)
            .image_view(shadow_map.array_view)
            .image_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL);
        let depth_img_info = vk::DescriptorImageInfo::default()
            .sampler(depth_sampler)
            .image_view(depth_target.view)
            .image_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL);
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
        let voxel_rt = voxel_rt::VoxelRtBrickmap::new(ctx)?;
        let rt_grid_info = voxel_rt.grid_descriptor_info();
        let rt_pool_info = voxel_rt.pool_descriptor_info();
        let env_cube = env_cube::EnvCubeResources::create(
            ctx,
            color_format,
            depth_format,
            env_cube_desc_sets,
        )?;
        let env_cube_img_info = env_cube.descriptor_image_info();
        let path_tracer = path_tracer::PathTracerResources::create(
            ctx,
            ext,
            &scene_ubos,
            depth_sampler,
            depth_target.view,
            env_cube_img_info,
            rt_grid_info,
            rt_pool_info,
            color_target.view,
        )?;
        let volumetric_fog = volumetric_fog::VolumetricFogResources::create(
            ctx,
            &scene_ubos,
            shadow_img_info,
            depth_sampler,
            depth_target.view,
            color_target.view,
        )?;
        for (fi, &dst_set) in descriptor_sets
            .iter()
            .chain(mirror_desc_sets.iter())
            .chain(env_cube.desc_sets.iter())
            .enumerate()
        {
            let slot = fi % FRAMES_IN_FLIGHT;
            let ubo_buf = if fi < FRAMES_IN_FLIGHT {
                &scene_ubos[slot]
            } else if fi < 2 * FRAMES_IN_FLIGHT {
                &mirror_ubos[slot]
            } else {
                &env_cube.ubos[slot]
            };
            let ubo_info = vk::DescriptorBufferInfo::default()
                .buffer(ubo_buf.buffer)
                .offset(0)
                .range(ubo_buf.size);
            let meta_info = vk::DescriptorBufferInfo::default()
                .buffer(chunk_meta_ssbos[slot].buffer)
                .offset(0)
                .range(chunk_meta_ssbos[slot].size);
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .buffer_info(std::slice::from_ref(&ubo_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(std::slice::from_ref(&hud_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&shadow_img_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&depth_img_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(5)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(std::slice::from_ref(&meta_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(7)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&refract_img_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(8)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&planar_refl_img_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(9)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&gi_img_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(10)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(std::slice::from_ref(&rt_grid_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(11)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(std::slice::from_ref(&rt_pool_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(12)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&env_cube_img_info)),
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
        let mesh_earlyz_fs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/voxel_mesh_earlyz.frag.spv")),
        )?;
        let mesh_envcube_fs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/voxel_mesh_envcube.frag.spv")),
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
            vk::CullModeFlags::BACK,
        )?;
        let mirror_flora_pipeline = build_flora_pipeline(
            ctx,
            pipeline_layout,
            flora_vs,
            flora_fs,
            color_format,
            depth_format,
            vk::CullModeFlags::NONE,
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
            vk::CullModeFlags::BACK,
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
        let solid_earlyz_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            mesh_vs,
            mesh_earlyz_fs,
            color_format,
            depth_format,
            true,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::BACK,
            true,
            true,
            false,
        )?;
        let solid_envcube_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            mesh_vs,
            mesh_envcube_fs,
            color_format,
            depth_format,
            true,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::BACK,
            true,
            true,
            false,
        )?;
        let mirror_solid_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            mesh_vs,
            mesh_fs,
            color_format,
            depth_format,
            true,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::FRONT,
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
            ctx.device.destroy_shader_module(mesh_earlyz_fs, None);
            ctx.device.destroy_shader_module(mesh_envcube_fs, None);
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
            scene_ubos,
            mirror_ubos,
            hud_buffer,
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
            flora_dirty_ranges: std::array::from_fn(|_| Vec::new()),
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
            active_chunk_keys: HashSet::new(),
            dynamic_tex_shifts: HashMap::new(),
            dynamic_rotations: HashMap::new(),
            retired_vb_slices: std::array::from_fn(|_| Vec::new()),
            retired_ib_slices: std::array::from_fn(|_| Vec::new()),
            last_fade_instant: Instant::now(),
            chunk_flash: HashMap::new(),
            edited_chunk_keys: HashSet::new(),
            lod_fade_parents: HashMap::new(),
            prev_covered_parents: HashSet::new(),
            last_cam_y: 0.0,
            last_sun_y: 0.4,
            last_mirror_plane: [0.0; 4],
            last_render_scale: 1.0,
            last_cam_depth: 0.0,
            last_time: 0.0,
            last_sun_screen: [0.5, 0.2, 0.0, 1.0],
            last_weather_params: [0.0; 4],
            last_ambient_params: [0.0; 4],
            lod0_upload_gen: 0,
            descriptor_set_layout,
            descriptor_pool,
            descriptor_sets,
            mirror_desc_sets,
            pipeline_layout,
            shadow_pipeline,
            flora_shadow_pipeline,
            sky_pipeline,
            solid_pipeline,
            solid_earlyz_pipeline,
            solid_envcube_pipeline,
            mirror_solid_pipeline,
            depth_prepass_pipeline,
            flora_pipeline,
            mirror_flora_pipeline,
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
            voxel_rt,
            env_cube,
            path_tracer,
            volumetric_fog,
            timestamp_pool,
            timestamp_period_ns,
            timestamp_written: [false; FRAMES_IN_FLIGHT],
            last_gpu_ms: [0.0; 8],
            debug_cfg: RenderDebugConfig::default(),
            destroyed: false,
        })
    }

}
