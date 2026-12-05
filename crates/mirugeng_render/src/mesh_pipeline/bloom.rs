//! Hafif Compute HDR Bloom (1/4 çözünürlükte 9-tap separable Gaussian blur + yumuşak bileşim).

use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme};
use gpu_allocator::MemoryLocation;

use crate::context::VulkanContext;

use super::pipelines::create_shader_module;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BloomPush {
    params: [u32; 4], // x: mode, y: dst_w, z: dst_h, w: 0
}

struct BloomTex {
    image: vk::Image,
    alloc: Option<Allocation>,
    view: vk::ImageView,
}

impl BloomTex {
    fn create(ctx: &VulkanContext, w: u32, h: u32, name: &str) -> Result<Self, String> {
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(vk::Format::R16G16B16A16_SFLOAT)
            .extent(vk::Extent3D {
                width: w,
                height: h,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::STORAGE)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        let image = unsafe {
            ctx.device
                .create_image(&info, None)
                .map_err(|e| format!("Bloom image hatasi ({name}): {e}"))?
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
            .map_err(|e| format!("Bloom alloc hatasi ({name}): {e}"))?;
        unsafe {
            ctx.device
                .bind_image_memory(image, alloc.memory(), alloc.offset())
                .map_err(|e| format!("Bloom bind hatasi ({name}): {e}"))?;
        }
        let view = unsafe {
            ctx.device
                .create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(vk::Format::R16G16B16A16_SFLOAT)
                        .subresource_range(
                            vk::ImageSubresourceRange::default()
                                .aspect_mask(vk::ImageAspectFlags::COLOR)
                                .level_count(1)
                                .layer_count(1),
                        ),
                    None,
                )
                .map_err(|e| format!("Bloom view hatasi ({name}): {e}"))?
        };
        Ok(Self {
            image,
            alloc: Some(alloc),
            view,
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
        if let Some(a) = self.alloc.take() {
            if let Ok(mut g) = ctx.allocator.lock() {
                let _ = g.free(a);
            }
        }
    }
}

pub(super) struct BloomResources {
    tex_a: BloomTex,
    tex_b: BloomTex,
    full_w: u32,
    full_h: u32,
    bloom_w: u32,
    bloom_h: u32,
    sampler: vk::Sampler,
    dsl: vk::DescriptorSetLayout,
    pipeline_layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    pool: vk::DescriptorPool,
    sets: [vk::DescriptorSet; 4], // 0: extract, 1: blur_h, 2: blur_v, 3: composite
}

impl BloomResources {
    pub(super) fn create(
        ctx: &VulkanContext,
        extent: vk::Extent2D,
        color_view: vk::ImageView,
    ) -> Result<Self, String> {
        let full_w = extent.width.max(1);
        let full_h = extent.height.max(1);
        let bloom_w = (full_w / 4).max(1);
        let bloom_h = (full_h / 4).max(1);
        let tex_a = BloomTex::create(ctx, bloom_w, bloom_h, "bloom_a")?;
        let tex_b = BloomTex::create(ctx, bloom_w, bloom_h, "bloom_b")?;

        let sampler = unsafe {
            ctx.device
                .create_sampler(
                    &vk::SamplerCreateInfo::default()
                        .mag_filter(vk::Filter::LINEAR)
                        .min_filter(vk::Filter::LINEAR)
                        .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                    None,
                )
                .map_err(|e| format!("Bloom sampler hatasi: {e}"))?
        };

        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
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
                .map_err(|e| format!("Bloom DSL hatasi: {e}"))?
        };
        let push = vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .offset(0)
            .size(std::mem::size_of::<BloomPush>() as u32);
        let pipeline_layout = unsafe {
            ctx.device
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default()
                        .set_layouts(std::slice::from_ref(&dsl))
                        .push_constant_ranges(std::slice::from_ref(&push)),
                    None,
                )
                .map_err(|e| format!("Bloom layout hatasi: {e}"))?
        };
        let cs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/bloom.comp.spv")),
        )?;
        let pipe_info = vk::ComputePipelineCreateInfo::default()
            .stage(
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(vk::ShaderStageFlags::COMPUTE)
                    .module(cs)
                    .name(c"main"),
            )
            .layout(pipeline_layout);
        let pipeline = unsafe {
            let r = ctx
                .device
                .create_compute_pipelines(vk::PipelineCache::null(), &[pipe_info], None)
                .map_err(|(_, e)| format!("Bloom pipeline hatasi: {e}"))?;
            ctx.device.destroy_shader_module(cs, None);
            r[0]
        };

        let pool_sizes = [
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(4),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(8),
        ];
        let pool = unsafe {
            ctx.device
                .create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .max_sets(4)
                        .pool_sizes(&pool_sizes),
                    None,
                )
                .map_err(|e| format!("Bloom pool hatasi: {e}"))?
        };
        let layouts = [dsl; 4];
        let alloc_sets = unsafe {
            ctx.device
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(pool)
                        .set_layouts(&layouts),
                )
                .map_err(|e| format!("Bloom sets hatasi: {e}"))?
        };
        let sets = [alloc_sets[0], alloc_sets[1], alloc_sets[2], alloc_sets[3]];

        let this = Self {
            tex_a,
            tex_b,
            full_w,
            full_h,
            bloom_w,
            bloom_h,
            sampler,
            dsl,
            pipeline_layout,
            pipeline,
            pool,
            sets,
        };
        this.update_sets(ctx, color_view);
        Ok(this)
    }

    fn update_sets(&self, ctx: &VulkanContext, color_view: vk::ImageView) {
        let write_set = |set: vk::DescriptorSet,
                         src: vk::ImageView,
                         dst_hdr: vk::ImageView,
                         rw_col: vk::ImageView| {
            let s_info = vk::DescriptorImageInfo::default()
                .sampler(self.sampler)
                .image_view(src)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
            let h_info = vk::DescriptorImageInfo::default()
                .image_view(dst_hdr)
                .image_layout(vk::ImageLayout::GENERAL);
            let c_info = vk::DescriptorImageInfo::default()
                .image_view(rw_col)
                .image_layout(vk::ImageLayout::GENERAL);
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&s_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(std::slice::from_ref(&h_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(std::slice::from_ref(&c_info)),
            ];
            unsafe {
                ctx.device.update_descriptor_sets(&writes, &[]);
            }
        };

        // 0: color_view -> tex_a
        write_set(self.sets[0], color_view, self.tex_a.view, color_view);
        // 1: tex_a -> tex_b (blur_h)
        write_set(self.sets[1], self.tex_a.view, self.tex_b.view, color_view);
        // 2: tex_b -> tex_a (blur_v)
        write_set(self.sets[2], self.tex_b.view, self.tex_a.view, color_view);
        // 3: tex_a + color_view -> color_view (composite)
        write_set(self.sets[3], self.tex_a.view, self.tex_b.view, color_view);
    }

    pub(super) fn resize(
        &mut self,
        ctx: &VulkanContext,
        extent: vk::Extent2D,
        color_view: vk::ImageView,
    ) -> Result<(), String> {
        self.tex_a.destroy(ctx);
        self.tex_b.destroy(ctx);
        self.full_w = extent.width.max(1);
        self.full_h = extent.height.max(1);
        self.bloom_w = (self.full_w / 4).max(1);
        self.bloom_h = (self.full_h / 4).max(1);
        self.tex_a = BloomTex::create(ctx, self.bloom_w, self.bloom_h, "bloom_a")?;
        self.tex_b = BloomTex::create(ctx, self.bloom_w, self.bloom_h, "bloom_b")?;
        self.update_sets(ctx, color_view);
        Ok(())
    }

    pub(super) fn dispatch(
        &self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        color_image: vk::Image,
    ) {
        let color_sub = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);
        let img_bar = |img: vk::Image,
                       old_l: vk::ImageLayout,
                       new_l: vk::ImageLayout,
                       src_s: vk::PipelineStageFlags2,
                       src_a: vk::AccessFlags2,
                       dst_s: vk::PipelineStageFlags2,
                       dst_a: vk::AccessFlags2| {
            vk::ImageMemoryBarrier2::default()
                .src_stage_mask(src_s)
                .src_access_mask(src_a)
                .dst_stage_mask(dst_s)
                .dst_access_mask(dst_a)
                .old_layout(old_l)
                .new_layout(new_l)
                .image(img)
                .subresource_range(color_sub)
        };

        unsafe {
            // color_target -> SHADER_READ_ONLY_OPTIMAL, tex_a -> GENERAL
            let b0 = [
                img_bar(
                    color_image,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_SAMPLED_READ,
                ),
                img_bar(
                    self.tex_a.image,
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::GENERAL,
                    vk::PipelineStageFlags2::TOP_OF_PIPE,
                    vk::AccessFlags2::empty(),
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_STORAGE_WRITE,
                ),
                img_bar(
                    self.tex_b.image,
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::GENERAL,
                    vk::PipelineStageFlags2::TOP_OF_PIPE,
                    vk::AccessFlags2::empty(),
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_STORAGE_WRITE,
                ),
            ];
            ctx.device
                .cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&b0));

            ctx.device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipeline);

            let run_pass = |set_idx: usize, mode: u32, w: u32, h: u32| {
                let push = BloomPush {
                    params: [mode, w, h, 0],
                };
                ctx.device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::COMPUTE,
                    self.pipeline_layout,
                    0,
                    std::slice::from_ref(&self.sets[set_idx]),
                    &[],
                );
                ctx.device.cmd_push_constants(
                    cmd,
                    self.pipeline_layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    bytemuck::bytes_of(&push),
                );
                ctx.device
                    .cmd_dispatch(cmd, w.div_ceil(8), h.div_ceil(8), 1);
            };

            // Pass 0: Extract + Downsample -> tex_a
            run_pass(0, 0, self.bloom_w, self.bloom_h);

            let b1 = [img_bar(
                self.tex_a.image,
                vk::ImageLayout::GENERAL,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::PipelineStageFlags2::COMPUTE_SHADER,
                vk::AccessFlags2::SHADER_STORAGE_WRITE,
                vk::PipelineStageFlags2::COMPUTE_SHADER,
                vk::AccessFlags2::SHADER_SAMPLED_READ,
            )];
            ctx.device
                .cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&b1));

            // Pass 1: Blur H (tex_a -> tex_b)
            run_pass(1, 1, self.bloom_w, self.bloom_h);

            let b2 = [
                img_bar(
                    self.tex_b.image,
                    vk::ImageLayout::GENERAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_STORAGE_WRITE,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_SAMPLED_READ,
                ),
                img_bar(
                    self.tex_a.image,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::ImageLayout::GENERAL,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_SAMPLED_READ,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_STORAGE_WRITE,
                ),
            ];
            ctx.device
                .cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&b2));

            // Pass 2: Blur V (tex_b -> tex_a)
            run_pass(2, 2, self.bloom_w, self.bloom_h);

            let b3 = [
                img_bar(
                    self.tex_a.image,
                    vk::ImageLayout::GENERAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_STORAGE_WRITE,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_SAMPLED_READ,
                ),
                img_bar(
                    color_image,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::ImageLayout::GENERAL,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_SAMPLED_READ,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_STORAGE_READ | vk::AccessFlags2::SHADER_STORAGE_WRITE,
                ),
            ];
            ctx.device
                .cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&b3));

            // Pass 3: Composite (tex_a + color_target -> color_target)
            run_pass(3, 3, self.full_w, self.full_h);

            // color_target -> COLOR_ATTACHMENT_OPTIMAL (HUD için hazır!)
            let b4 = [img_bar(
                color_image,
                vk::ImageLayout::GENERAL,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                vk::PipelineStageFlags2::COMPUTE_SHADER,
                vk::AccessFlags2::SHADER_STORAGE_WRITE,
                vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                vk::AccessFlags2::COLOR_ATTACHMENT_READ
                    | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
            )];
            ctx.device
                .cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&b4));
        }
    }

    pub(super) fn destroy(&mut self, ctx: &VulkanContext) {
        self.tex_a.destroy(ctx);
        self.tex_b.destroy(ctx);
        unsafe {
            ctx.device.destroy_sampler(self.sampler, None);
            ctx.device.destroy_descriptor_pool(self.pool, None);
            ctx.device.destroy_pipeline(self.pipeline, None);
            ctx.device.destroy_pipeline_layout(self.pipeline_layout, None);
            ctx.device.destroy_descriptor_set_layout(self.dsl, None);
        }
    }
}
