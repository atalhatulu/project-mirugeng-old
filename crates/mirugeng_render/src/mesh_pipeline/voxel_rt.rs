//! 2-Seviyeli GPU Voxel Ray Tracing (Brickmap) SSBO kaynakları.
//! `brick_grid` (`64×64×64` tuğla = `1 MB`) + `brick_pool` (`8×8×8` mikro-voksel, max `8 MB`).

use ash::vk;
use gpu_allocator::MemoryLocation;

use crate::context::VulkanContext;

use super::gpu_resources::GpuBuf;

pub const RT_GRID_BYTES: u64 = (64 * 64 * 64 * std::mem::size_of::<u32>()) as u64;
pub const RT_POOL_MAX_BYTES: u64 = (16_384 * 128 * std::mem::size_of::<u32>()) as u64;

pub(super) struct VoxelRtBrickmap {
    grid_staging: GpuBuf,
    grid_gpu: GpuBuf,
    pool_staging: GpuBuf,
    pool_gpu: GpuBuf,
    pending_copy_bytes: Option<u64>,
}

impl VoxelRtBrickmap {
    pub(super) fn new(ctx: &VulkanContext) -> Result<Self, String> {
        let grid_staging = GpuBuf::create(
            ctx,
            RT_GRID_BYTES,
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryLocation::CpuToGpu,
            "rt_brick_grid_staging",
        )?;
        let grid_gpu = GpuBuf::create(
            ctx,
            RT_GRID_BYTES,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            MemoryLocation::GpuOnly,
            "rt_brick_grid_gpu",
        )?;
        let pool_staging = GpuBuf::create(
            ctx,
            RT_POOL_MAX_BYTES,
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryLocation::CpuToGpu,
            "rt_brick_pool_staging",
        )?;
        let pool_gpu = GpuBuf::create(
            ctx,
            RT_POOL_MAX_BYTES,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            MemoryLocation::GpuOnly,
            "rt_brick_pool_gpu",
        )?;

        Ok(Self {
            grid_staging,
            grid_gpu,
            pool_staging,
            pool_gpu,
            pending_copy_bytes: None,
        })
    }

    pub(super) fn grid_descriptor_info(&self) -> vk::DescriptorBufferInfo {
        vk::DescriptorBufferInfo::default()
            .buffer(self.grid_gpu.buffer)
            .offset(0)
            .range(RT_GRID_BYTES)
    }

    pub(super) fn pool_descriptor_info(&self) -> vk::DescriptorBufferInfo {
        vk::DescriptorBufferInfo::default()
            .buffer(self.pool_gpu.buffer)
            .offset(0)
            .range(RT_POOL_MAX_BYTES)
    }

    pub(super) fn upload(&mut self, grid: &[u32], pool: &[u32]) {
        let g_bytes = bytemuck::cast_slice::<u32, u8>(grid);
        if g_bytes.len() as u64 != RT_GRID_BYTES {
            return;
        }
        if let Some(dst) = self
            .grid_staging
            .allocation
            .as_mut()
            .and_then(|a| a.mapped_slice_mut())
        {
            dst[..g_bytes.len()].copy_from_slice(g_bytes);
        }
        let p_bytes = bytemuck::cast_slice::<u32, u8>(pool);
        let copy_len = (p_bytes.len() as u64).min(RT_POOL_MAX_BYTES).max(4);
        if let Some(dst) = self
            .pool_staging
            .allocation
            .as_mut()
            .and_then(|a| a.mapped_slice_mut())
        {
            let n = p_bytes.len().min(RT_POOL_MAX_BYTES as usize);
            if n > 0 {
                dst[..n].copy_from_slice(&p_bytes[..n]);
            } else {
                dst[..4].fill(0);
            }
        }
        self.pending_copy_bytes = Some(copy_len);
    }

    pub(super) fn record_upload(&mut self, ctx: &VulkanContext, cmd: vk::CommandBuffer) {
        let Some(pool_bytes) = self.pending_copy_bytes.take() else {
            return;
        };
        let grid_reg = vk::BufferCopy::default().size(RT_GRID_BYTES);
        let pool_reg = vk::BufferCopy::default().size(pool_bytes);
        unsafe {
            ctx.device.cmd_copy_buffer(
                cmd,
                self.grid_staging.buffer,
                self.grid_gpu.buffer,
                std::slice::from_ref(&grid_reg),
            );
            ctx.device.cmd_copy_buffer(
                cmd,
                self.pool_staging.buffer,
                self.pool_gpu.buffer,
                std::slice::from_ref(&pool_reg),
            );
            let barriers = [
                vk::BufferMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(
                        vk::PipelineStageFlags2::FRAGMENT_SHADER
                            | vk::PipelineStageFlags2::COMPUTE_SHADER,
                    )
                    .dst_access_mask(vk::AccessFlags2::SHADER_STORAGE_READ)
                    .buffer(self.grid_gpu.buffer)
                    .size(RT_GRID_BYTES),
                vk::BufferMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(
                        vk::PipelineStageFlags2::FRAGMENT_SHADER
                            | vk::PipelineStageFlags2::COMPUTE_SHADER,
                    )
                    .dst_access_mask(vk::AccessFlags2::SHADER_STORAGE_READ)
                    .buffer(self.pool_gpu.buffer)
                    .size(pool_bytes),
            ];
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().buffer_memory_barriers(&barriers),
            );
        }
    }

    pub(super) fn destroy(&mut self, ctx: &VulkanContext) {
        self.grid_staging.destroy(ctx);
        self.grid_gpu.destroy(ctx);
        self.pool_staging.destroy(ctx);
        self.pool_gpu.destroy(ctx);
    }
}
