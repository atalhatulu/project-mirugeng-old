//! `GpuOnly` Mega-Buffer Free-List Sub-Allocator (Arena) + Multi-Draw Indirect (MDI) Metadata.
//!
//! - Tüm statik ve dinamik voksel chunk'ları tek büyük saf VRAM (`GpuOnly`) Vertex ve Index tamponlarında yaşar.
//! - Her chunk için ayrı `vk::Buffer` açılmaz (`CpuToGpu` BAR şişmesi ve buffer parçalanması 0).
//! - Eski dilimler 2-kare ertelenmiş kuyrukta (`FRAMES_IN_FLIGHT`) serbest bırakılarak GPU yarış koşulu önlenir.

use bytemuck::{Pod, Zeroable};

/// Tek büyük `GpuOnly` Vertex Mega-Buffer kapasitesi: 64M köşe × 8 B = 512 MB saf VRAM.
pub(super) const ARENA_VERTEX_CAP: u32 = 64 * 1024 * 1024;
/// Tek büyük `GpuOnly` Index Mega-Buffer kapasitesi: 96M indeks × 4 B = 384 MB saf VRAM.
pub(super) const ARENA_INDEX_CAP: u32 = 96 * 1024 * 1024;
/// Kare başı zero-stall Ring Staging Buffer boyutu: 64 MB (`CpuToGpu`, `TRANSFER_SRC`).
pub(super) const STAGING_RING_BYTES: u64 = 64 * 1024 * 1024;
/// Tek çizim geçişinde maksimum Multi-Draw Indirect komutu (`16,384` görünür chunk).
pub(super) const MAX_MDI_DRAWS: usize = 16_384;

/// GPU `binding = 5` SSBO (`std430`) chunk metaverisi — `gl_InstanceIndex` ile okunur (96 bayt).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(super) struct GpuChunkMeta {
    /// `xyz`: kamera-merkezli (RTE) chunk başlangıcı (m), `w`: `voxel_m`
    pub(super) origin_scale: [f32; 4],
    /// `x`: `fade_u32`, `y`: `flash_u32`, `z`: phys/held/hovered bitleri, `w`: `chunk_hash`
    pub(super) flags: [u32; 4],
    /// `xyz`: kamera-merkezli (RTE) AABB alt köşe (m), `w`: `tex_shift_bits`
    pub(super) aabb_min: [f32; 4],
    /// `xyz`: kamera-merkezli (RTE) AABB üst köşe (m)
    pub(super) aabb_max: [f32; 4],
    /// Dinamik fiziksel cisimler için 3B birim dönüş quaternion'ı `[x, y, z, w]` (`[0,0,0,1]` = dönüş yok).
    pub(super) rot_quat: [f32; 4],
    /// `xyz`: alt-chunk yerel başlangıcından bloğun gerçek ağırlık merkezine (CoM) ofset (m).
    pub(super) pivot_local: [f32; 4],
}

/// Mega-Buffer içinde bir chunk'ın kapladığı eleman dilimi (köşe veya indeks adedi).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ArenaSlice {
    pub(super) offset: u32,
    pub(super) len: u32,
}

/// `record_and_blit` başında (frame fence bittikten sonra!) `staging_buffers[slot]` üzerinden
/// `GpuOnly` Mega-Buffer Arena'ya aktarılacak ham veri paketi (ASLA chunk düşmez, yarış koşulu 0!).
pub(super) struct PendingDmaBlob {
    pub(super) key: (u8, i32, i32, i32),
    pub(super) dst_is_index: bool,
    pub(super) dst_offset: u64,
    pub(super) bytes: Vec<u8>,
}

/// Mega-Buffer içindeki bir dinamik/akış chunk'ının hafif kaydı (ayrı `vk::Buffer` YOK!).
#[derive(Clone, Copy, Debug)]
pub(super) struct ArenaDynamicChunk {
    pub(super) key: (u8, i32, i32, i32),
    pub(super) origin: [f32; 3],
    pub(super) voxel_m: f32,
    pub(super) aabb_min: [f32; 3],
    pub(super) aabb_max: [f32; 3],
    pub(super) solid_vb: Option<ArenaSlice>,
    pub(super) solid_ib: Option<ArenaSlice>,
    pub(super) solid_index_count: u32,
    pub(super) dir_index_counts: [u32; 6],
    pub(super) water_vb: Option<ArenaSlice>,
    pub(super) water_ib: Option<ArenaSlice>,
    pub(super) water_index_count: u32,
    pub(super) voxel_count: u32,
    /// `true` yalnızca tüm DMA kopyaları `GpuOnly` Arena'ya işlendikten sonra olur (0 Z-fighting / 0 boşluk!).
    pub(super) gpu_ready: bool,
}

/// Birleştirici (coalescing) Free-List alt-tahsisçi (`O(free_blocks)`, < 1 µs).
pub(super) struct FreeListArena {
    capacity: u32,
    used: u32,
    /// `offset` sırasına göre sıralı boş aralıklar `(offset, len)`.
    free_list: Vec<(u32, u32)>,
}

impl FreeListArena {
    pub(super) fn new(capacity: u32) -> Self {
        Self {
            capacity,
            used: 0,
            free_list: vec![(0, capacity)],
        }
    }

    pub(super) fn reset(&mut self) {
        self.used = 0;
        self.free_list.clear();
        self.free_list.push((0, self.capacity));
    }

    /// `count` elemanlık ardışık dilim ayırır (best-fit -> uçuş sırasında arena parçalanmasını en aza indirir).
    pub(super) fn alloc(&mut self, count: u32) -> Option<ArenaSlice> {
        if count == 0 {
            return Some(ArenaSlice { offset: 0, len: 0 });
        }
        let mut best_idx: Option<usize> = None;
        let mut best_len = u32::MAX;
        for (i, &(_, len)) in self.free_list.iter().enumerate() {
            if len >= count && len < best_len {
                best_len = len;
                best_idx = Some(i);
                if len == count {
                    break;
                }
            }
        }
        if let Some(i) = best_idx {
            let (off, len) = self.free_list[i];
            if len == count {
                self.free_list.remove(i);
            } else {
                self.free_list[i] = (off + count, len - count);
            }
            self.used += count;
            return Some(ArenaSlice {
                offset: off,
                len: count,
            });
        }
        None
    }

    /// Serbest bırakılan dilimi sıralı listeye ekler ve bitişik boşlukları anında birleştirir.
    pub(super) fn free(&mut self, slice: ArenaSlice) {
        if slice.len == 0 {
            return;
        }
        self.used = self.used.saturating_sub(slice.len);
        let pos = self
            .free_list
            .partition_point(|&(off, _)| off < slice.offset);
        self.free_list.insert(pos, (slice.offset, slice.len));

        // Sağ komşu ile birleştir
        if pos + 1 < self.free_list.len() {
            let (o0, l0) = self.free_list[pos];
            let (o1, l1) = self.free_list[pos + 1];
            if o0 + l0 == o1 {
                self.free_list[pos] = (o0, l0 + l1);
                self.free_list.remove(pos + 1);
            }
        }
        // Sol komşu ile birleştir
        if pos > 0 {
            let (o0, l0) = self.free_list[pos - 1];
            let (o1, l1) = self.free_list[pos];
            if o0 + l0 == o1 {
                self.free_list[pos - 1] = (o0, l0 + l1);
                self.free_list.remove(pos);
            }
        }
    }

    pub(super) fn used_elements(&self) -> u32 {
        self.used
    }
}
