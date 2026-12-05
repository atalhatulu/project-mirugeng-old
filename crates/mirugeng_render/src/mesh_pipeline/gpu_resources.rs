//! Vulkan tamponları (`GpuBuf`), render hedefleri (`RenderTargetImage`), CSM `ShadowMapArray` ve dinamik chunk kaynakları.

use ash::vk;
use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme};
use gpu_allocator::MemoryLocation;

use crate::context::VulkanContext;

pub(super) struct GpuBuf {
    pub(super) buffer: vk::Buffer,
    pub(super) allocation: Option<Allocation>,
    pub(super) size: u64,
}

impl GpuBuf {
    pub(super) fn create(
        ctx: &VulkanContext,
        size: u64,
        usage: vk::BufferUsageFlags,
        location: MemoryLocation,
        name: &str,
    ) -> Result<Self, String> {
        let alloc_size = size.max(16);
        let info = vk::BufferCreateInfo::default()
            .size(alloc_size)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let buffer = unsafe {
            ctx.device
                .create_buffer(&info, None)
                .map_err(|e| format!("Buffer olusturulamadi ({name}): {e}"))?
        };
        let requirements = unsafe { ctx.device.get_buffer_memory_requirements(buffer) };
        let allocation = ctx
            .allocator
            .lock()
            .map_err(|_| "Allocator kilitlenemedi".to_string())?
            .allocate(&AllocationCreateDesc {
                name,
                requirements,
                location,
                linear: true,
                allocation_scheme: AllocationScheme::GpuAllocatorManaged,
            })
            .map_err(|e| format!("Buffer bellegi ayrilamadi ({name}): {e}"))?;
        unsafe {
            ctx.device
                .bind_buffer_memory(buffer, allocation.memory(), allocation.offset())
                .map_err(|e| format!("Buffer bellegi baglanamadi ({name}): {e}"))?;
        }
        Ok(Self {
            buffer,
            allocation: Some(allocation),
            size: alloc_size,
        })
    }

    pub(super) fn upload_gpu_only(
        ctx: &VulkanContext,
        bytes: &[u8],
        usage: vk::BufferUsageFlags,
        name: &str,
    ) -> Result<Self, String> {
        let size = (bytes.len() as u64).max(16);
        let mut staging = Self::create(
            ctx,
            size,
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryLocation::CpuToGpu,
            "mesh_staging",
        )?;
        if !bytes.is_empty() {
            if let Some(alloc) = staging.allocation.as_mut() {
                if let Some(mapped) = alloc.mapped_slice_mut() {
                    mapped[..bytes.len()].copy_from_slice(bytes);
                }
            }
        }
        let gpu_buf = Self::create(
            ctx,
            size,
            usage | vk::BufferUsageFlags::TRANSFER_DST,
            MemoryLocation::GpuOnly,
            name,
        )?;
        if !bytes.is_empty() {
            let copy = vk::BufferCopy {
                src_offset: 0,
                dst_offset: 0,
                size: bytes.len() as u64,
            };
            ctx.execute_immediate(|cmd| unsafe {
                ctx.device
                    .cmd_copy_buffer(cmd, staging.buffer, gpu_buf.buffer, &[copy]);
            })?;
        }
        staging.destroy(ctx);
        Ok(gpu_buf)
    }

    pub(super) fn destroy(&mut self, ctx: &VulkanContext) {
        if let Some(alloc) = self.allocation.take() {
            if let Ok(mut allocator) = ctx.allocator.lock() {
                let _ = allocator.free(alloc);
            }
        }
        if self.buffer != vk::Buffer::null() {
            unsafe {
                ctx.device.destroy_buffer(self.buffer, None);
            }
            self.buffer = vk::Buffer::null();
        }
    }
}

pub(super) struct RenderTargetImage {
    pub(super) image: vk::Image,
    pub(super) view: vk::ImageView,
    pub(super) allocation: Option<Allocation>,
    pub(super) extent: vk::Extent2D,
}

impl RenderTargetImage {
    pub(super) fn create(
        ctx: &VulkanContext,
        extent: vk::Extent2D,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        aspect: vk::ImageAspectFlags,
        name: &str,
    ) -> Result<Self, String> {
        let safe_ext = vk::Extent2D {
            width: extent.width.max(1),
            height: extent.height.max(1),
        };
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: safe_ext.width,
                height: safe_ext.height,
                depth: 1,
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
                .map_err(|e| format!("Image olusturulamadi ({name}): {e}"))?
        };
        let req = unsafe { ctx.device.get_image_memory_requirements(image) };
        let allocation = ctx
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
            .map_err(|e| format!("Image bellegi ayrilamadi ({name}): {e}"))?;
        unsafe {
            ctx.device
                .bind_image_memory(image, allocation.memory(), allocation.offset())
                .map_err(|e| format!("Image bellegi baglanamadi ({name}): {e}"))?;
        }
        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: aspect,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            });
        let view = unsafe {
            ctx.device
                .create_image_view(&view_info, None)
                .map_err(|e| format!("ImageView olusturulamadi ({name}): {e}"))?
        };
        Ok(Self {
            image,
            view,
            allocation: Some(allocation),
            extent: safe_ext,
        })
    }

    pub(super) fn destroy(&mut self, ctx: &VulkanContext) {
        if self.view != vk::ImageView::null() {
            unsafe {
                ctx.device.destroy_image_view(self.view, None);
            }
            self.view = vk::ImageView::null();
        }
        if let Some(alloc) = self.allocation.take() {
            if let Ok(mut allocator) = ctx.allocator.lock() {
                let _ = allocator.free(alloc);
            }
        }
        if self.image != vk::Image::null() {
            unsafe {
                ctx.device.destroy_image(self.image, None);
            }
            self.image = vk::Image::null();
        }
    }
}

pub(super) struct ShadowMapArray {
    pub(super) image: vk::Image,
    pub(super) array_view: vk::ImageView,
    pub(super) layer_views: [vk::ImageView; 2],
    pub(super) sampler: vk::Sampler,
    pub(super) allocation: Option<Allocation>,
}

impl ShadowMapArray {
    pub(super) fn create(ctx: &VulkanContext, res: u32) -> Result<Self, String> {
        let format = vk::Format::D32_SFLOAT;
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: res,
                height: res,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(2)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);

        let image = unsafe {
            ctx.device
                .create_image(&info, None)
                .map_err(|e| format!("ShadowMap image olusturulamadi: {e}"))?
        };
        let req = unsafe { ctx.device.get_image_memory_requirements(image) };
        let allocation = ctx
            .allocator
            .lock()
            .map_err(|_| "Allocator kilitlenemedi".to_string())?
            .allocate(&AllocationCreateDesc {
                name: "csm_shadow_map_array",
                requirements: req,
                location: MemoryLocation::GpuOnly,
                linear: false,
                allocation_scheme: AllocationScheme::GpuAllocatorManaged,
            })
            .map_err(|e| format!("ShadowMap bellegi ayrilamadi: {e}"))?;
        unsafe {
            ctx.device
                .bind_image_memory(image, allocation.memory(), allocation.offset())
                .map_err(|e| format!("ShadowMap bellegi baglanamadi: {e}"))?;
        }

        let array_view = unsafe {
            ctx.device
                .create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::TYPE_2D_ARRAY)
                        .format(format)
                        .subresource_range(vk::ImageSubresourceRange {
                            aspect_mask: vk::ImageAspectFlags::DEPTH,
                            base_mip_level: 0,
                            level_count: 1,
                            base_array_layer: 0,
                            layer_count: 2,
                        }),
                    None,
                )
                .map_err(|e| format!("ShadowMap array_view hatasi: {e}"))?
        };

        let mut layer_views = [vk::ImageView::null(); 2];
        for (i, lv) in layer_views.iter_mut().enumerate() {
            *lv = unsafe {
                ctx.device
                    .create_image_view(
                        &vk::ImageViewCreateInfo::default()
                            .image(image)
                            .view_type(vk::ImageViewType::TYPE_2D)
                            .format(format)
                            .subresource_range(vk::ImageSubresourceRange {
                                aspect_mask: vk::ImageAspectFlags::DEPTH,
                                base_mip_level: 0,
                                level_count: 1,
                                base_array_layer: i as u32,
                                layer_count: 1,
                            }),
                        None,
                    )
                    .map_err(|e| format!("ShadowMap layer_view[{i}] hatasi: {e}"))?
            };
        }

        let sampler = unsafe {
            ctx.device
                .create_sampler(
                    &vk::SamplerCreateInfo::default()
                        .mag_filter(vk::Filter::LINEAR)
                        .min_filter(vk::Filter::LINEAR)
                        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_BORDER)
                        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_BORDER)
                        .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_BORDER)
                        .border_color(vk::BorderColor::FLOAT_OPAQUE_WHITE)
                        .compare_enable(true)
                        .compare_op(vk::CompareOp::LESS_OR_EQUAL),
                    None,
                )
                .map_err(|e| format!("ShadowMap sampler hatasi: {e}"))?
        };

        Ok(Self {
            image,
            array_view,
            layer_views,
            sampler,
            allocation: Some(allocation),
        })
    }

    pub(super) fn destroy(&mut self, ctx: &VulkanContext) {
        unsafe {
            if self.sampler != vk::Sampler::null() {
                ctx.device.destroy_sampler(self.sampler, None);
                self.sampler = vk::Sampler::null();
            }
            for lv in &mut self.layer_views {
                if *lv != vk::ImageView::null() {
                    ctx.device.destroy_image_view(*lv, None);
                    *lv = vk::ImageView::null();
                }
            }
            if self.array_view != vk::ImageView::null() {
                ctx.device.destroy_image_view(self.array_view, None);
                self.array_view = vk::ImageView::null();
            }
        }
        if let Some(alloc) = self.allocation.take() {
            if let Ok(mut allocator) = ctx.allocator.lock() {
                let _ = allocator.free(alloc);
            }
        }
        if self.image != vk::Image::null() {
            unsafe {
                ctx.device.destroy_image(self.image, None);
            }
            self.image = vk::Image::null();
        }
    }
}
