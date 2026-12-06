//! 6-düzlemli Frustum Culling, chunk çizim kayıtları ve kare istatistikleri.

use glam::{Mat4, Vec3, Vec4};

/// Tek bir chunk çizim kaydı (Mega Vertex/Index tamponu içindeki dilim).
#[derive(Clone, Copy, Debug)]
pub struct ChunkDrawRecord {
    pub key: (u8, i32, i32, i32),
    pub disabled: bool,
    pub origin: [f32; 3],
    pub voxel_m: f32,
    pub aabb_min: [f32; 3],
    pub aabb_max: [f32; 3],
    pub vertex_offset: i32,
    pub vertex_count: u32,
    pub index_offset: u32,
    pub index_count: u32,
    pub water_vertex_offset: i32,
    pub water_vertex_count: u32,
    pub water_index_offset: u32,
    pub water_index_count: u32,
    pub voxel_count: u32,
}

/// Canlı akış veya düzenlenen bir chunk'ın GPU'ya sıfır-beklemeli yükleme verisi.
pub struct DynamicChunkUpload<'a> {
    pub key: (u8, i32, i32, i32),
    pub origin: [f32; 3],
    pub voxel_m: f32,
    pub span_m: f32,
    pub vertex_bytes: &'a [u8],
    pub index_bytes: &'a [u8],
    pub index_count: u32,
    pub water_vertex_bytes: &'a [u8],
    pub water_index_bytes: &'a [u8],
    pub water_index_count: u32,
    pub voxel_count: u32,
}

/// Kare içi frustum culling, voksel ve üçgen istatistikleri.
#[derive(Clone, Copy, Debug, Default)]
pub struct MeshFrameStats {
    pub total_chunks: u32,
    pub rendered_chunks: u32,
    pub culled_chunks: u32,
    pub rendered_triangles: u64,
    pub rendered_voxels: u64,
    pub lod_voxels: [u64; 10],
}

/// 6 düzlemli görüş kesik-piramidi (Gribb-Hartmann frustum çıkarımı).
pub(super) fn extract_frustum_planes(vp: Mat4) -> [Vec4; 6] {
    let r0 = vp.row(0);
    let r1 = vp.row(1);
    let r2 = vp.row(2);
    let r3 = vp.row(3);
    let raw = [
        r3 + r0, // Left
        r3 - r0, // Right
        r3 + r1, // Bottom
        r3 - r1, // Top
        r2,      // Near (Vulkan Z in [0..1])
        r3 - r2, // Far
    ];
    raw.map(|p| {
        let len = Vec3::new(p.x, p.y, p.z).length().max(1e-6);
        p / len
    })
}

#[inline]
pub(super) fn aabb_in_frustum(planes: &[Vec4; 6], min: [f32; 3], max: [f32; 3]) -> bool {
    for p in planes {
        let px = if p.x >= 0.0 { max[0] } else { min[0] };
        let py = if p.y >= 0.0 { max[1] } else { min[1] };
        let pz = if p.z >= 0.0 { max[2] } else { min[2] };
        if p.x * px + p.y * py + p.z * pz + p.w < 0.0 {
            return false;
        }
    }
    true
}
