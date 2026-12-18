//! 3B Voksel Işık Hacmi (GPU Compute Radiance Volume — Mini Lumen).
//! Oyuncunun etrafındaki `96 × 64 × 96` (`0.50 m` hücre -> `48 × 32 × 48 m`) 3B alanda
//! doluluk bilgisini alır, gökyüzü görünürlüğü ve renkli sekme ışığını compute shader ile
//! fiziksel duvar oklüzyonuyla yayar; `voxel_mesh.frag` donanım trilinear filtresiyle okur.

use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme};
use gpu_allocator::MemoryLocation;

use crate::context::VulkanContext;

use super::gpu_resources::GpuBuf;
use super::pipelines::create_shader_module;

pub const GI_DIM_XZ: u32 = 64;
pub const GI_DIM_Y: u32 = 48;
pub const GI_CELL_M: f32 = 0.75;
pub const GI_VOXEL_COUNT: usize = (GI_DIM_XZ * GI_DIM_Y * GI_DIM_XZ) as usize;
/// Varsayılan kademeli yayılım sabitleri (kalite ayarıyla dinamik geçilir).
const GI_STEPS_PER_FRAME: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GiPush {
    dims_pass: [i32; 4],
    sun_col_day: [f32; 4],
}

struct Image3DRes {
    image: vk::Image,
    view: vk::ImageView,
    alloc: Option<Allocation>,
    layout: vk::ImageLayout,
}

impl Image3DRes {
    fn create(
        ctx: &VulkanContext,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        name: &str,
    ) -> Result<Self, String> {
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_3D)
            .format(format)
            .extent(vk::Extent3D {
                width: GI_DIM_XZ,
                height: GI_DIM_Y,
                depth: GI_DIM_XZ,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);

        let image = unsafe {
            ctx.device
                .create_image(&info, None)
                .map_err(|e| format!("GI 3D image hatasi ({name}): {e}"))?
        };
        let req = unsafe { ctx.device.get_image_memory_requirements(image) };
        let alloc = ctx
            .allocator
            .lock()
            .map_err(|_| "Allocator kilitlenemedi".to_string())?
            .allocate(&AllocationCreateDesc {
                name,
                requirements: req,
                location: MemoryLocation::GpuOnly,
                linear: false,
                allocation_scheme: AllocationScheme::GpuAllocatorManaged,
            })
            .map_err(|e| format!("GI 3D bellek hatasi ({name}): {e}"))?;
        unsafe {
            ctx.device
                .bind_image_memory(image, alloc.memory(), alloc.offset())
                .map_err(|e| format!("GI 3D bind hatasi ({name}): {e}"))?;
        }
        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_3D)
            .format(format)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            });
        let view = unsafe {
            ctx.device
                .create_image_view(&view_info, None)
                .map_err(|e| format!("GI 3D view hatasi ({name}): {e}"))?
        };
        Ok(Self {
            image,
            view,
            alloc: Some(alloc),
            layout: vk::ImageLayout::UNDEFINED,
        })
    }

    fn destroy(&mut self, ctx: &VulkanContext) {
        unsafe {
            if self.view != vk::ImageView::null() {
                ctx.device.destroy_image_view(self.view, None);
                self.view = vk::ImageView::null();
            }
            if self.image != vk::Image::null() {
                ctx.device.destroy_image(self.image, None);
                self.image = vk::Image::null();
            }
        }
        if let Some(alloc) = self.alloc.take() {
            if let Ok(mut guard) = ctx.allocator.lock() {
                let _ = guard.free(alloc);
            }
        }
    }
}

pub(super) struct VoxelGiVolume {
    occ_tex: Image3DRes,
    rad_a: Image3DRes,
    rad_b: Image3DRes,
    staging_occ: GpuBuf,
    sampler: vk::Sampler,
    dsl: vk::DescriptorSetLayout,
    pipeline_layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    pool: vk::DescriptorPool,
    /// `[0]`: rad_a -> rad_b, `[1]`: rad_b -> rad_a
    sets: [vk::DescriptorSet; 2],
    pending_upload: bool,
    pending_inject: bool,
    remaining_steps: u32,
    initial_steps: u32,
    pub(super) origin_m: [f32; 3],
    pub(super) initialized: bool,
}

impl VoxelGiVolume {
    pub(super) fn new(ctx: &VulkanContext) -> Result<Self, String> {
        let occ_tex = Image3DRes::create(
            ctx,
            vk::Format::R8_UINT,
            vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::STORAGE,
            "gi_occ_3d",
        )?;
        let rad_a = Image3DRes::create(
            ctx,
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED,
            "gi_rad_a_3d",
        )?;
        let rad_b = Image3DRes::create(
            ctx,
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED,
            "gi_rad_b_3d",
        )?;

        let staging_occ = GpuBuf::create(
            ctx,
            GI_VOXEL_COUNT as u64,
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryLocation::CpuToGpu,
            "gi_occ_staging",
        )?;

        let sampler_info = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::LINEAR)
            .min_filter(vk::Filter::LINEAR)
            .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE);
        let sampler = unsafe {
            ctx.device
                .create_sampler(&sampler_info, None)
                .map_err(|e| format!("GI sampler hatasi: {e}"))?
        };

        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(2)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
        ];
        let dsl = unsafe {
            ctx.device
                .create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                    None,
                )
                .map_err(|e| format!("GI DSL hatasi: {e}"))?
        };

        let push_range = [vk::PushConstantRange {
            stage_flags: vk::ShaderStageFlags::COMPUTE,
            offset: 0,
            size: std::mem::size_of::<GiPush>() as u32,
        }];
        let set_layouts = [dsl];
        let pipeline_layout = unsafe {
            ctx.device
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default()
                        .set_layouts(&set_layouts)
                        .push_constant_ranges(&push_range),
                    None,
                )
                .map_err(|e| format!("GI pipeline layout hatasi: {e}"))?
        };

        let spv = include_bytes!(concat!(env!("OUT_DIR"), "/gi_propagate.comp.spv"));
        let module = create_shader_module(ctx, spv)?;
        let stage = vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::COMPUTE)
            .module(module)
            .name(c"main");
        let pipe_info = [vk::ComputePipelineCreateInfo::default()
            .stage(stage)
            .layout(pipeline_layout)];
        let pipeline = unsafe {
            let p = ctx
                .device
                .create_compute_pipelines(vk::PipelineCache::null(), &pipe_info, None)
                .map_err(|(_, e)| format!("GI compute pipeline hatasi: {e}"))?[0];
            ctx.device.destroy_shader_module(module, None);
            p
        };

        let pool_sizes = [vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::STORAGE_IMAGE)
            .descriptor_count(6)];
        let pool = unsafe {
            ctx.device
                .create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .max_sets(2)
                        .pool_sizes(&pool_sizes),
                    None,
                )
                .map_err(|e| format!("GI descriptor pool hatasi: {e}"))?
        };
        let alloc_layouts = [dsl, dsl];
        let alloc_sets = unsafe {
            ctx.device
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(pool)
                        .set_layouts(&alloc_layouts),
                )
                .map_err(|e| format!("GI descriptor set hatasi: {e}"))?
        };
        let sets = [alloc_sets[0], alloc_sets[1]];

        let occ_info = vk::DescriptorImageInfo::default()
            .image_view(occ_tex.view)
            .image_layout(vk::ImageLayout::GENERAL);
        let rad_a_info = vk::DescriptorImageInfo::default()
            .image_view(rad_a.view)
            .image_layout(vk::ImageLayout::GENERAL);
        let rad_b_info = vk::DescriptorImageInfo::default()
            .image_view(rad_b.view)
            .image_layout(vk::ImageLayout::GENERAL);

        // Set 0: occ, in=rad_a, out=rad_b
        // Set 1: occ, in=rad_b, out=rad_a
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_set(sets[0])
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(std::slice::from_ref(&occ_info)),
            vk::WriteDescriptorSet::default()
                .dst_set(sets[0])
                .dst_binding(1)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(std::slice::from_ref(&rad_a_info)),
            vk::WriteDescriptorSet::default()
                .dst_set(sets[0])
                .dst_binding(2)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(std::slice::from_ref(&rad_b_info)),
            vk::WriteDescriptorSet::default()
                .dst_set(sets[1])
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(std::slice::from_ref(&occ_info)),
            vk::WriteDescriptorSet::default()
                .dst_set(sets[1])
                .dst_binding(1)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(std::slice::from_ref(&rad_b_info)),
            vk::WriteDescriptorSet::default()
                .dst_set(sets[1])
                .dst_binding(2)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(std::slice::from_ref(&rad_a_info)),
        ];
        unsafe {
            ctx.device.update_descriptor_sets(&writes, &[]);
        }

        Ok(Self {
            occ_tex,
            rad_a,
            rad_b,
            staging_occ,
            sampler,
            dsl,
            pipeline_layout,
            pipeline,
            pool,
            sets,
            pending_upload: true,
            pending_inject: true,
            remaining_steps: 10,
            initial_steps: 4,
            origin_m: [0.0, 0.0, 0.0],
            initialized: false,
        })
    }

    pub(super) fn descriptor_image_info(&self) -> vk::DescriptorImageInfo {
        vk::DescriptorImageInfo::default()
            .sampler(self.sampler)
            .image_view(self.rad_a.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
    }

    pub(super) fn upload_occupancy(
        &mut self,
        origin_m: [f32; 3],
        occ_bytes: &[u8],
        total_steps: u32,
        initial_steps: u32,
    ) {
        if occ_bytes.len() != GI_VOXEL_COUNT {
            return;
        }
        if let Some(dst) = self
            .staging_occ
            .allocation
            .as_mut()
            .and_then(|a| a.mapped_slice_mut())
        {
            dst[..GI_VOXEL_COUNT].copy_from_slice(occ_bytes);
        }
        self.origin_m = origin_m;
        self.pending_upload = true;
        self.pending_inject = true;
        self.remaining_steps = total_steps.max(2);
        self.initial_steps = initial_steps.max(2);
        self.initialized = true;
    }

    pub(super) fn mark_sun_dirty(&mut self, total_steps: u32, initial_steps: u32) {
        if self.initialized {
            self.pending_inject = true;
            self.remaining_steps = total_steps.max(2);
            self.initial_steps = initial_steps.max(2);
        }
    }

    /// Gerekliyse doluluk 3D dokusunu GPU'ya kopyalar ve 14 adımlı compute ışık yayılımını çalıştırır.
    /// Her zaman `rad_a`'yı `SHADER_READ_ONLY_OPTIMAL` düzeninde bırakır.
    pub(super) fn record_update(
        &mut self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        sun_bounce_rgb: [f32; 3],
        day_t: f32,
    ) {
        let sub = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };

        if !self.pending_upload && !self.pending_inject && self.remaining_steps == 0 {
            // İlk karede bile `rad_a` SHADER_READ_ONLY_OPTIMAL düzeninde olmalı
            if self.rad_a.layout != vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL {
                let b = [vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                    .src_access_mask(vk::AccessFlags2::empty())
                    .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(self.rad_a.layout)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .image(self.rad_a.image)
                    .subresource_range(sub)];
                unsafe {
                    ctx.device
                        .cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&b));
                }
                self.rad_a.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
            }
            return;
        }

        // 1) Staging buffer -> occ_tex (TRANSFER_DST -> GENERAL)
        if self.pending_upload {
            let to_dst = [vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_READ)
                .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .old_layout(self.occ_tex.layout)
                .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .image(self.occ_tex.image)
                .subresource_range(sub)];
            unsafe {
                ctx.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&to_dst),
                );
            }
            let region = vk::BufferImageCopy::default()
                .buffer_offset(0)
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .image_extent(vk::Extent3D {
                    width: GI_DIM_XZ,
                    height: GI_DIM_Y,
                    depth: GI_DIM_XZ,
                });
            unsafe {
                ctx.device.cmd_copy_buffer_to_image(
                    cmd,
                    self.staging_occ.buffer,
                    self.occ_tex.image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    std::slice::from_ref(&region),
                );
            }
            let to_gen = [vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_STORAGE_READ)
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::GENERAL)
                .image(self.occ_tex.image)
                .subresource_range(sub)];
            unsafe {
                ctx.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&to_gen),
                );
            }
            self.occ_tex.layout = vk::ImageLayout::GENERAL;
            self.pending_upload = false;
        }

        // 2) rad_a ve rad_b -> GENERAL
        let to_gen = [
            vk::ImageMemoryBarrier2::default()
                .src_stage_mask(
                    vk::PipelineStageFlags2::FRAGMENT_SHADER
                        | vk::PipelineStageFlags2::COMPUTE_SHADER,
                )
                .src_access_mask(vk::AccessFlags2::SHADER_READ)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(
                    vk::AccessFlags2::SHADER_STORAGE_WRITE | vk::AccessFlags2::SHADER_STORAGE_READ,
                )
                .old_layout(self.rad_a.layout)
                .new_layout(vk::ImageLayout::GENERAL)
                .image(self.rad_a.image)
                .subresource_range(sub),
            vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_READ)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(
                    vk::AccessFlags2::SHADER_STORAGE_WRITE | vk::AccessFlags2::SHADER_STORAGE_READ,
                )
                .old_layout(self.rad_b.layout)
                .new_layout(vk::ImageLayout::GENERAL)
                .image(self.rad_b.image)
                .subresource_range(sub),
        ];
        unsafe {
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_gen),
            );
        }
        self.rad_a.layout = vk::ImageLayout::GENERAL;
        self.rad_b.layout = vk::ImageLayout::GENERAL;

        // 3) Pass 0: Yalnızca yeni doluluk/güneş geldiğinde enjeksiyon çalışır -> rad_a (sets[1] out = rad_a)
        let gx = GI_DIM_XZ / 4;
        let gy = GI_DIM_Y / 4;
        let gz = GI_DIM_XZ / 4;

        let steps_now = if self.pending_inject {
            unsafe {
                ctx.device
                    .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipeline);
                ctx.device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::COMPUTE,
                    self.pipeline_layout,
                    0,
                    &[self.sets[1]],
                    &[],
                );
                let push0 = GiPush {
                    dims_pass: [GI_DIM_XZ as i32, GI_DIM_Y as i32, GI_DIM_XZ as i32, 0],
                    sun_col_day: [sun_bounce_rgb[0], sun_bounce_rgb[1], sun_bounce_rgb[2], day_t],
                };
                ctx.device.cmd_push_constants(
                    cmd,
                    self.pipeline_layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    bytemuck::bytes_of(&push0),
                );
                ctx.device.cmd_dispatch(cmd, gx, 1, gz);
            }
            self.pending_inject = false;
            self.initial_steps.min(self.remaining_steps)
        } else {
            unsafe {
                ctx.device
                    .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipeline);
            }
            GI_STEPS_PER_FRAME.min(self.remaining_steps)
        };
        // Her karede çift sayıda adım çalıştır -> sonuç daima `rad_a` üzerinde kalır!
        let steps_even = (steps_now / 2) * 2;

        // 4) Pass 1: Kademeli ping-pong yayılım (0.78M invocation/kare -> < 0.12 ms GPU!)
        let push1 = GiPush {
            dims_pass: [GI_DIM_XZ as i32, GI_DIM_Y as i32, GI_DIM_XZ as i32, 1],
            sun_col_day: [sun_bounce_rgb[0], sun_bounce_rgb[1], sun_bounce_rgb[2], day_t],
        };
        for step in 0..steps_even {
            let written_img = if step % 2 == 0 {
                self.rad_a.image
            } else {
                self.rad_b.image
            };
            let mem_b = [vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_STORAGE_READ)
                .old_layout(vk::ImageLayout::GENERAL)
                .new_layout(vk::ImageLayout::GENERAL)
                .image(written_img)
                .subresource_range(sub)];
            unsafe {
                ctx.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&mem_b),
                );
                ctx.device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::COMPUTE,
                    self.pipeline_layout,
                    0,
                    &[self.sets[(step & 1) as usize]],
                    &[],
                );
                ctx.device.cmd_push_constants(
                    cmd,
                    self.pipeline_layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    bytemuck::bytes_of(&push1),
                );
                ctx.device.cmd_dispatch(cmd, gx, gy, gz);
            }
        }
        self.remaining_steps = self.remaining_steps.saturating_sub(steps_even);

        // 5) rad_a -> SHADER_READ_ONLY_OPTIMAL (fragment shader trilinear okuma için)
        let to_read = [vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
            .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
            .old_layout(vk::ImageLayout::GENERAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .image(self.rad_a.image)
            .subresource_range(sub)];
        unsafe {
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_read),
            );
        }
        self.rad_a.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
    }

    pub(super) fn destroy(&mut self, ctx: &VulkanContext) {
        self.occ_tex.destroy(ctx);
        self.rad_a.destroy(ctx);
        self.rad_b.destroy(ctx);
        self.staging_occ.destroy(ctx);
        unsafe {
            ctx.device.destroy_sampler(self.sampler, None);
            ctx.device.destroy_descriptor_pool(self.pool, None);
            ctx.device.destroy_pipeline(self.pipeline, None);
            ctx.device
                .destroy_pipeline_layout(self.pipeline_layout, None);
            ctx.device.destroy_descriptor_set_layout(self.dsl, None);
        }
    }
}
