//! Dinamik 6-yüzlü Çevre Küp Haritası (`256×256` RGBA16F, kare başına 1 yüz güncelleme).
//! Crosshair odaklanmasa bile tüm ayna yüzlerinin ağaçları, çimenleri, bulutları ve gökyüzünü yansıtmasını sağlar.

use ash::vk;
use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme};
use gpu_allocator::MemoryLocation;

use super::{GpuBuf, MeshSceneUniforms, RenderTargetImage, FRAMES_IN_FLIGHT};
use crate::VulkanContext;

pub const ENV_CUBE_RES: u32 = 256;

pub(super) struct EnvCubeResources {
    pub image: vk::Image,
    pub allocation: Option<Allocation>,
    pub cube_view: vk::ImageView,
    pub face_views: [vk::ImageView; 6],
    pub depth: RenderTargetImage,
    pub sampler: vk::Sampler,
    pub ubos: [GpuBuf; FRAMES_IN_FLIGHT],
    pub desc_sets: [vk::DescriptorSet; FRAMES_IN_FLIGHT],
    pub face_cursor: usize,
}

impl EnvCubeResources {
    pub fn create(
        ctx: &VulkanContext,
        color_format: vk::Format,
        depth_format: vk::Format,
        desc_sets: [vk::DescriptorSet; FRAMES_IN_FLIGHT],
    ) -> Result<Self, String> {
        let img_info = vk::ImageCreateInfo::default()
            .flags(vk::ImageCreateFlags::CUBE_COMPATIBLE)
            .image_type(vk::ImageType::TYPE_2D)
            .format(color_format)
            .extent(vk::Extent3D {
                width: ENV_CUBE_RES,
                height: ENV_CUBE_RES,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(6)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(
                vk::ImageUsageFlags::COLOR_ATTACHMENT
                    | vk::ImageUsageFlags::SAMPLED
                    | vk::ImageUsageFlags::TRANSFER_DST,
            )
            .initial_layout(vk::ImageLayout::UNDEFINED);

        let image = unsafe {
            ctx.device
                .create_image(&img_info, None)
                .map_err(|e| format!("EnvCube image hatasi: {e}"))?
        };
        let reqs = unsafe { ctx.device.get_image_memory_requirements(image) };
        let alloc = ctx
            .allocator
            .lock()
            .map_err(|_| "Allocator kilitlenemedi".to_string())?
            .allocate(&AllocationCreateDesc {
                name: "env_cube_color",
                requirements: reqs,
                location: MemoryLocation::GpuOnly,
                linear: false,
                allocation_scheme: AllocationScheme::GpuAllocatorManaged,
            })
            .map_err(|e| format!("EnvCube bellek hatasi: {e}"))?;
        unsafe {
            ctx.device
                .bind_image_memory(image, alloc.memory(), alloc.offset())
                .map_err(|e| format!("EnvCube bind hatasi: {e}"))?;
        }

        let cube_view = unsafe {
            ctx.device
                .create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::CUBE)
                        .format(color_format)
                        .subresource_range(vk::ImageSubresourceRange {
                            aspect_mask: vk::ImageAspectFlags::COLOR,
                            base_mip_level: 0,
                            level_count: 1,
                            base_array_layer: 0,
                            layer_count: 6,
                        }),
                    None,
                )
                .map_err(|e| format!("EnvCube cube view hatasi: {e}"))?
        };

        let mut face_views = [vk::ImageView::null(); 6];
        for (layer, fv) in face_views.iter_mut().enumerate() {
            *fv = unsafe {
                ctx.device
                    .create_image_view(
                        &vk::ImageViewCreateInfo::default()
                            .image(image)
                            .view_type(vk::ImageViewType::TYPE_2D)
                            .format(color_format)
                            .subresource_range(vk::ImageSubresourceRange {
                                aspect_mask: vk::ImageAspectFlags::COLOR,
                                base_mip_level: 0,
                                level_count: 1,
                                base_array_layer: layer as u32,
                                layer_count: 1,
                            }),
                        None,
                    )
                    .map_err(|e| format!("EnvCube face view {layer} hatasi: {e}"))?
            };
        }

        // İlk kullanımda 6 yüzün tamamını temizleyip SHADER_READ_ONLY_OPTIMAL'a al
        let all_sub = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 6,
        };
        ctx.execute_immediate(|cmd| unsafe {
            let to_clear = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .image(image)
                .subresource_range(all_sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&to_clear)),
            );
            ctx.device.cmd_clear_color_image(
                cmd,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &vk::ClearColorValue {
                    float32: [0.35, 0.50, 0.72, 1.0],
                },
                &[all_sub],
            );
            let to_read = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .image(image)
                .subresource_range(all_sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&to_read)),
            );
        })?;

        let depth = RenderTargetImage::create(
            ctx,
            vk::Extent2D {
                width: ENV_CUBE_RES,
                height: ENV_CUBE_RES,
            },
            depth_format,
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
            vk::ImageAspectFlags::DEPTH,
            "env_cube_depth",
        )?;

        let sampler = unsafe {
            ctx.device
                .create_sampler(
                    &vk::SamplerCreateInfo::default()
                        .mag_filter(vk::Filter::LINEAR)
                        .min_filter(vk::Filter::LINEAR)
                        .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
                        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                    None,
                )
                .map_err(|e| format!("EnvCube sampler hatasi: {e}"))?
        };

        let ubos = [
            GpuBuf::create(
                ctx,
                std::mem::size_of::<MeshSceneUniforms>() as u64,
                vk::BufferUsageFlags::UNIFORM_BUFFER,
                MemoryLocation::CpuToGpu,
                "env_cube_ubo_0",
            )?,
            GpuBuf::create(
                ctx,
                std::mem::size_of::<MeshSceneUniforms>() as u64,
                vk::BufferUsageFlags::UNIFORM_BUFFER,
                MemoryLocation::CpuToGpu,
                "env_cube_ubo_1",
            )?,
        ];

        Ok(Self {
            image,
            allocation: Some(alloc),
            cube_view,
            face_views,
            depth,
            sampler,
            ubos,
            desc_sets,
            face_cursor: 0,
        })
    }

    /// Vulkan Cubemap spesifikasyonuna tam uyumlu 6 yüz kamera matrisi (`view_proj`, `inv_view_proj`).
    pub fn face_view_proj(face: usize) -> (glam::Mat4, glam::Mat4) {
        let (dir, down) = match face % 6 {
            0 => (glam::Vec3::X, glam::Vec3::NEG_Y),
            1 => (glam::Vec3::NEG_X, glam::Vec3::NEG_Y),
            2 => (glam::Vec3::Y, glam::Vec3::Z),
            3 => (glam::Vec3::NEG_Y, glam::Vec3::NEG_Z),
            4 => (glam::Vec3::Z, glam::Vec3::NEG_Y),
            _ => (glam::Vec3::NEG_Z, glam::Vec3::NEG_Y),
        };
        let view = glam::Mat4::look_to_rh(glam::Vec3::ZERO, dir, down);
        let proj = glam::Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 1.0, 0.25, 20000.0);
        let vp = proj * view;
        (vp, vp.inverse())
    }

    pub fn update_ubo(&mut self, slot: usize, face: usize, base_ubo: &MeshSceneUniforms) {
        let (vp, inv_vp) = Self::face_view_proj(face);
        let mut cubo = *base_ubo;
        cubo.view_proj = vp.to_cols_array_2d();
        cubo.inv_view_proj = inv_vp.to_cols_array_2d();
        cubo.mirror_plane = [0.0; 4]; // Cubemap düzlem kesimi yapmaz
        cubo.screen_hud_params = [ENV_CUBE_RES as f32, ENV_CUBE_RES as f32, -2.0, 0.0];
        let bytes = bytemuck::bytes_of(&cubo);
        if let Some(alloc) = self.ubos[slot].allocation.as_mut() {
            if let Some(mapped) = alloc.mapped_slice_mut() {
                mapped[..bytes.len()].copy_from_slice(bytes);
            }
        }
    }

    pub fn descriptor_image_info(&self) -> vk::DescriptorImageInfo {
        vk::DescriptorImageInfo::default()
            .sampler(self.sampler)
            .image_view(self.cube_view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
    }

    pub fn destroy(&mut self, ctx: &VulkanContext) {
        for u in &mut self.ubos {
            u.destroy(ctx);
        }
        self.depth.destroy(ctx);
        unsafe {
            ctx.device.destroy_sampler(self.sampler, None);
            for fv in self.face_views {
                ctx.device.destroy_image_view(fv, None);
            }
            ctx.device.destroy_image_view(self.cube_view, None);
            ctx.device.destroy_image(self.image, None);
        }
        if let Some(alloc) = self.allocation.take() {
            if let Ok(mut guard) = ctx.allocator.lock() {
                let _ = guard.free(alloc);
            }
        }
    }
}
