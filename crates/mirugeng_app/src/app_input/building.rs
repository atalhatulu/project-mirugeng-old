//! Bakış hedefi hesaplama, sürükle-inşa ve atomik nesne yerleştirme mekanikleri.

use crate::MirugengApp;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlaceBlockReason {
    NoTarget,
    BlockedByPlayer,
    BlockedBySolid,
}

impl MirugengApp {
    /// Yerleştirilecek bloğun iç hacminin doğal arazi vokselleriyle çakışıp çakışmadığını denetler.
    fn overlaps_terrain_voxels(&self, pos: glam::DVec3, he: glam::Vec3) -> bool {
        let cy = pos.y + he.y as f64;
        let dx = (he.x as f64 * 0.55).max(0.02);
        let dy = (he.y as f64 * 0.55).max(0.02);
        let dz = (he.z as f64 * 0.55).max(0.02);
        let samples = [
            glam::DVec3::new(pos.x, cy, pos.z),
            glam::DVec3::new(pos.x + dx, cy, pos.z),
            glam::DVec3::new(pos.x - dx, cy, pos.z),
            glam::DVec3::new(pos.x, cy, pos.z + dz),
            glam::DVec3::new(pos.x, cy, pos.z - dz),
            glam::DVec3::new(pos.x, cy + dy, pos.z),
        ];
        samples.iter().any(|&p| self.world.is_solid_at_f64(p))
    }

    /// Doğal flora/prop objelerine (`SPECIES_PROP_CACTUS_BASE..SPECIES_OBJ_BASE`: kaktüs, kaya, mantar, yatık kütük)
    /// kamera ışınıyla kesişim testi: `Some((species_idx, instance_idx, merkez_dvec3, yaricap))`.
    pub(super) fn raycast_natural_prop(
        &self,
        eye: glam::DVec3,
        fwd: glam::Vec3,
        max_dist: f32,
    ) -> Option<(usize, usize, glam::DVec3, f32)> {
        use mirugeng_render::flora::{
            SPECIES_OBJ_BASE, SPECIES_PROP_CACTUS_BASE, SPECIES_PROP_LOG_BASE,
            SPECIES_PROP_MUSHROOM_BASE, SPECIES_PROP_ROCK_BASE,
        };
        let d = fwd.normalize_or_zero().as_dvec3();
        if d.length_squared() < 1e-6 {
            return None;
        }
        let anchor = self.cached_flora_anchor;
        let max_d = max_dist as f64;
        let mut best: Option<(f64, usize, usize, glam::DVec3, f32)> = None;
        for sp in SPECIES_PROP_CACTUS_BASE..SPECIES_OBJ_BASE {
            let (base_r, base_cy) = if sp < SPECIES_PROP_ROCK_BASE {
                (0.45f64, 0.90f64) // Kaktüs
            } else if sp < SPECIES_PROP_MUSHROOM_BASE {
                (0.62f64, 0.42f64) // Doğal kaya
            } else if sp < SPECIES_PROP_LOG_BASE {
                (0.35f64, 0.24f64) // Mantar
            } else {
                (0.75f64, 0.30f64) // Yatık kütük
            };
            for (idx, inst) in self.cached_base_flora[sp].iter().enumerate() {
                let s = inst.pos_scale[3].abs().max(0.25) as f64;
                let wx = anchor.x + inst.pos_scale[0] as f64;
                let wy = anchor.y + inst.pos_scale[1] as f64;
                let wz = anchor.z + inst.pos_scale[2] as f64;
                if self.trees.is_chopped(wx, wz) {
                    continue;
                }
                let center = glam::DVec3::new(wx, wy + base_cy * s, wz);
                let r = base_r * s;
                let oc = center - eye;
                let proj = oc.dot(d);
                if proj < 0.1 || proj > max_d + r {
                    continue;
                }
                let perp2 = oc.length_squared() - proj * proj;
                if perp2 <= r * r {
                    let hit_t = (proj - (r * r - perp2).sqrt()).max(0.05);
                    if hit_t <= max_d && best.map_or(true, |b| hit_t < b.0) {
                        best = Some((hit_t, sp, idx, center, r as f32));
                    }
                }
            }
        }
        best.map(|(_, sp, idx, c, r)| (sp, idx, c, r))
    }

    fn compute_drag_place_end(&self, start: glam::DVec3) -> glam::DVec3 {
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let step = self.inventory.build_scale() as f64;
        let fallback = if self.inventory.build_axis == crate::inventory::BuildAxisMode::Auto {
            self.compute_place_target().map(|(p, _)| p)
        } else {
            None
        };
        crate::inventory::InventoryState::project_drag_end(
            start,
            eye,
            fwd,
            self.inventory.build_axis,
            fallback,
            step,
            self.inventory.drag_extra_y,
        )
    }

    pub(super) fn finish_drag_place(&mut self) {
        let Some(start) = self.inventory.drag_place_start.take() else {
            if matches!(
                self.compute_place_target_checked(),
                Err(PlaceBlockReason::BlockedByPlayer)
            ) {
                self.inventory.set_toast("OYUNCU GOVDESI ENGELLIYOR!");
                self.menu_dirty = true;
            }
            return;
        };
        let end = self.compute_drag_place_end(start);
        self.inventory.drag_extra_y = 0;
        self.inventory.drag_dims = None;
        self.menu_dirty = true;
        let scale = self.inventory.build_scale();
        let step = scale as f64;
        let max_span = if scale <= 0.25 { 16 } else { 12 };
        let (_, _, cells) =
            crate::inventory::InventoryState::compute_drag_cells(start, end, step, max_span);
        let Some(item) = self.inventory.active_item() else {
            return;
        };
        let he = item.half_extents() * scale;
        let pf = self.player.feet_pos;
        let mut placed_any = false;
        let mut blocked_by_player = false;
        let mut out_of_blocks = false;
        let cost = item.piece_cost_for_scale(scale);
        for pos in cells {
            if self.inventory.overlaps_any(pos, he) || self.overlaps_terrain_voxels(pos, he) {
                continue;
            }
            if crate::inventory::InventoryState::overlaps_player_aabb(pf, pos, he) {
                blocked_by_player = true;
                continue;
            }
            if !self.inventory.consume_item(item, cost) {
                self.inventory.set_toast(format!(
                    "YETERSIZ: {} ({} PARCA GEREKLI)",
                    item.short_label(),
                    cost
                ));
                out_of_blocks = true;
                self.menu_dirty = true;
                break;
            }
            self.inventory.place(item, pos, 0.0, scale);
            placed_any = true;
        }
        if placed_any {
            self.audio.play(crate::audio::SoundId::BlockPlace);
            self.effects
                .trigger_swing_styled(crate::drops::SwingStyle::PlaceBlock);
        } else if blocked_by_player && !out_of_blocks {
            self.inventory.set_toast("OYUNCU GOVDESI ENGELLIYOR!");
            self.menu_dirty = true;
        }
    }

    /// Crosshair altındaki hedefi (canlı, yerleştirilmiş blok, devrik gövde/ağaç, dikili ağaç,
    /// düşmüş eşya veya doğal arazi) tespit edip 3B outline kutusu + Türkçe etiketi döndürür.
    /// `(merkez, yarı_boyutlar, mode_w [1=inşa, 2=kır, 3=hedef], etiket, vurgu_renk_kodu)`.
    pub(crate) fn compute_look_target(&self) -> Option<(glam::DVec3, glam::Vec3, f32, String, u8)> {
        use mirugeng_render::{HUD_CYAN, HUD_GOLD, HUD_GREEN, HUD_RED};
        let step = self.inventory.build_scale() as f64;
        let max_span = if step <= 0.25 { 16 } else { 12 };
        if let Some(start) = self.inventory.drag_break_start {
            let eye = self.player.eye_position_f64();
            let (fwd, _, _) = self.player.basis();
            let end = self
                .inventory
                .raycast_objects(eye, fwd, 24.0)
                .map(|(idx, _, _)| self.inventory.objects[idx].pos)
                .unwrap_or(start);
            let (center, he, _) =
                crate::inventory::InventoryState::compute_drag_cells(start, end, step, max_span);
            return Some((center, he, 2.0, "KIRMA ALANI".to_string(), HUD_RED));
        }
        if let Some(start) = self.inventory.drag_place_start {
            let end = self.compute_drag_place_end(start);
            let (center, he, _) =
                crate::inventory::InventoryState::compute_drag_cells(start, end, step, max_span);
            return Some((center, he, 1.0, "INSA ALANI".to_string(), HUD_CYAN));
        }

        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let holding_placeable = self
            .inventory
            .active_item()
            .is_some_and(|k| k.is_placeable());

        if let Some(kind) = self.effects.grabbed_item_kind() {
            if let Some(idx) = self.effects.grabbed_drop {
                if let Some(d) = self.effects.drops.get(idx) {
                    return Some((
                        d.pos,
                        glam::Vec3::splat(0.45),
                        6.0,
                        format!("TASIYOR: {} (SOL:FIRLAT)", kind.short_label()),
                        HUD_GOLD,
                    ));
                }
            }
        }

        const HARVEST_REACH_M: f32 = 3.6;

        // 1. Avlanabilir canlılar (3.6 m — raycast hitbox ile %100 eşleştirilmiş kutu)
        if self.creatures_enabled {
            if let Some((c_idx, _, _)) = self.creatures.raycast_creature(eye, fwd, HARVEST_REACH_M) {
                if let Some(c) = self
                    .creatures
                    .creatures
                    .get(c_idx)
                    .filter(|c| c.kind != crate::creatures::CreatureKind::Butterfly)
                {
                    let r = (c.kind.hit_radius() as f32) * c.scale;
                    let cy_off = c.kind.hit_height_offset() * c.scale as f64;
                    let center = glam::DVec3::new(c.pos.x, c.pos.y + cy_off, c.pos.z);
                    return Some((
                        center,
                        glam::Vec3::new(r, r, r),
                        5.0,
                        format!("{} {}/{}", c.kind.label_tr(), c.hp, c.max_hp),
                        HUD_RED,
                    ));
                }
            }
        }

        // 2. Yerdeki yatay ağaç gövdesi (2.0 m)
        if let Some((log_idx, _, _)) = self.trees.raycast_rolling_log(eye, fwd, HARVEST_REACH_M) {
            if let Some(log) = self.trees.rolling_logs.get(log_idx) {
                let hx = (log.axis_dir.x.abs() * log.length * 0.55).max(0.55);
                let hz = (log.axis_dir.y.abs() * log.length * 0.55).max(0.55);
                return Some((
                    log.pos,
                    glam::Vec3::new(hx, 0.55, hz),
                    6.0,
                    format!("AGAC GOVDESI {}/{}", log.hp, log.max_hp),
                    HUD_GOLD,
                ));
            }
        }

        // 3. Yerdeki devrik ağaç (dalları kırpılmamış, 2.0 m)
        if let Some((ft_idx, _, hit_pos)) = self.trees.raycast_fallen_tree(eye, fwd, HARVEST_REACH_M)
        {
            if let Some(ft) = self.trees.falling.get(ft_idx) {
                return Some((
                    hit_pos,
                    glam::Vec3::splat(3.5 * ft.scale),
                    4.0,
                    format!(
                        "{} (DAL {}/{})",
                        crate::tree_harvest::tree_species_label(ft.species_idx),
                        ft.branch_hp,
                        crate::tree_harvest::FALLEN_BRANCH_MAX_HP
                    ),
                    HUD_GREEN,
                ));
            }
        }

        // 4. Dikili ağaç gövdesi (2.0 m) — tam vurulacak noktada %100 tam voksel-kutu önizlemesi!
        if let Some(hit) = crate::tree_harvest::raycast_tree_trunk(
            eye,
            fwd,
            HARVEST_REACH_M,
            self.cached_flora_anchor,
            &self.cached_base_flora,
            &self.trees.chopped,
        ) {
            let hit_p = eye + fwd.as_dvec3() * hit.dist as f64;
            let bite_r = self.tree_bite_radius();
            return Some((
                hit_p,
                glam::Vec3::splat(bite_r),
                3.0,
                crate::tree_harvest::tree_species_label(hit.species_idx).to_string(),
                HUD_GREEN,
            ));
        }

        // 4.5. Doğa objeleri (Kaya, Yatık Kütük, Mantar, Kaktüs — 3.6 m)
        if let Some((sp, _, prop_center, prop_r)) =
            self.raycast_natural_prop(eye, fwd, HARVEST_REACH_M)
        {
            use mirugeng_render::flora::{
                SPECIES_PROP_LOG_BASE, SPECIES_PROP_MUSHROOM_BASE, SPECIES_PROP_ROCK_BASE,
            };
            let (lbl, col) = if sp < SPECIES_PROP_ROCK_BASE {
                ("KAKTUS", HUD_GREEN)
            } else if sp < SPECIES_PROP_MUSHROOM_BASE {
                ("DOGAL KAYA (KAZMA)", HUD_GOLD)
            } else if sp < SPECIES_PROP_LOG_BASE {
                ("MANTAR (TOPLA)", HUD_GREEN)
            } else {
                ("YATIK KUTUK", HUD_GOLD)
            };
            return Some((
                prop_center,
                glam::Vec3::splat(prop_r),
                3.0,
                lbl.to_string(),
                col,
            ));
        }

        // 5. Yerdeki düşmüş 3B eşyalar (4.5 m) — MC tarzı ince çerçeve!
        if let Some((d_idx, _, d_pos)) = self.effects.raycast_drop(eye, fwd, 4.5) {
            if let Some(drop) = self.effects.drops.get(d_idx) {
                return Some((
                    d_pos,
                    glam::Vec3::splat(0.22),
                    2.5,
                    format!("{} X{}", drop.kind.short_label(), drop.count),
                    HUD_GOLD,
                ));
            }
        }

        // 6. Oyuncunun yerleştirdiği blok / cisim (8.0 m) — MC tarzı keskin blok dış hattı!
        if let Some((o_idx, _, _)) = self.inventory.raycast_objects(eye, fwd, 8.0) {
            if let Some(obj) = self.inventory.objects.get(o_idx) {
                let lbl = obj.kind.short_label().to_string();
                if holding_placeable {
                    if let Some((pos, he)) = self.compute_place_target() {
                        return Some((
                            glam::DVec3::new(pos.x, pos.y + he.y as f64, pos.z),
                            he,
                            1.0,
                            lbl,
                            HUD_CYAN,
                        ));
                    }
                }
                let ohe = obj.half_extents();
                return Some((
                    glam::DVec3::new(obj.pos.x, obj.pos.y + ohe.y as f64, obj.pos.z),
                    ohe + glam::Vec3::splat(0.008),
                    2.5,
                    lbl,
                    HUD_CYAN,
                ));
            }
        }

        // 7. Doğal arazi veya vokselleştirilmiş ağaç (3.6 m) — %100 tam voksel-kutu önizlemesi!
        let mut t = 0.15f32;
        while t <= 3.6 {
            let p = eye + fwd.as_dvec3() * t as f64;
            if self.world.is_solid_at_f64(p) {
                let [vx, vy, vz] = mirugeng_voxel::EditableMicroWorld::world_to_voxel_f64(p);
                let mat = self.world.get_voxel(vx, vy, vz);
                use mirugeng_voxel::material;
                let is_wood = matches!(
                    mat,
                    material::WOOD
                        | material::BIRCH_WOOD
                        | material::LEAVES
                        | material::BIRCH_LEAVES
                        | material::AUTUMN_LEAVES
                        | material::CHERRY_LEAVES
                );
                let (lbl, accent) = match mat {
                    material::STONE | material::MOSS_STONE | material::WET_GRAVEL => {
                        ("TAS (KAZMA)", HUD_GOLD)
                    }
                    material::BASALT | material::VOLCANIC_SAND => ("BAZALT (KAZMA)", HUD_GOLD),
                    material::CRYSTAL => ("KRISTAL (KAZMA)", HUD_CYAN),
                    material::SAND => ("KUM", HUD_GOLD),
                    material::SNOW => ("KAR", HUD_CYAN),
                    material::BIRCH_WOOD => ("HUS GOVDESI", HUD_GREEN),
                    material::WOOD => ("AGAC GOVDESI", HUD_GREEN),
                    material::CHERRY_LEAVES => ("KIRAZ YAPRAGI", HUD_GREEN),
                    material::LEAVES | material::BIRCH_LEAVES | material::AUTUMN_LEAVES => {
                        ("YAPRAK", HUD_GREEN)
                    }
                    material::DIRT => ("TOPRAK", HUD_GREEN),
                    _ => ("CIMEN / TOPRAK", HUD_GREEN),
                };
                if holding_placeable && !is_wood {
                    if let Some((pos, he)) = self.compute_place_target() {
                        return Some((
                            glam::DVec3::new(pos.x, pos.y + he.y as f64, pos.z),
                            he,
                            1.0,
                            lbl.to_string(),
                            accent,
                        ));
                    }
                }
                let sphere_r = if is_wood {
                    if self
                        .inventory
                        .active_item()
                        .is_some_and(|k| k.tree_chop_power() >= 2)
                    {
                        0.30
                    } else {
                        0.22
                    }
                } else {
                    0.55
                };
                return Some((p, glam::Vec3::splat(sphere_r), 3.0, lbl.to_string(), accent));
            }
            t += 0.04;
        }

        if holding_placeable {
            return self.compute_place_target().map(|(pos, he)| {
                (
                    glam::DVec3::new(pos.x, pos.y + he.y as f64, pos.z),
                    he,
                    1.0,
                    "YERLESTIR".to_string(),
                    HUD_CYAN,
                )
            });
        }
        None
    }

    /// Aktif hotbar öğesinin nereye koyulacağını hesaplar (sağ tık ve 3B yerleştirme outline önizlemesi paylaşır).
    pub(crate) fn compute_place_target(&self) -> Option<(glam::DVec3, glam::Vec3)> {
        self.compute_place_target_checked().ok()
    }

    fn compute_place_target_checked(&self) -> Result<(glam::DVec3, glam::Vec3), PlaceBlockReason> {
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let item = self
            .inventory
            .active_item()
            .ok_or(PlaceBlockReason::NoTarget)?;
        if !item.is_placeable() {
            return Err(PlaceBlockReason::NoTarget);
        }
        let is_cube = item.species_idx() == mirugeng_render::flora::SPECIES_OBJ_CUBE;
        let is_grid_block = matches!(
            item.species_idx(),
            mirugeng_render::flora::SPECIES_OBJ_CUBE
                | mirugeng_render::flora::SPECIES_OBJ_WORKBENCH
                | mirugeng_render::flora::SPECIES_OBJ_FURNACE
        );
        let scale = if is_cube {
            self.inventory.build_scale()
        } else {
            1.0
        };
        let step_d = scale as f64;
        let half_d = step_d * 0.5;
        let he = item.half_extents() * scale;
        let fwd_d = fwd.normalize_or_zero().as_dvec3();

        // 1. Önce yerleştirilmiş mevcut atomik nesnelere çarpma kontrolü
        let obj_hit = self.inventory.raycast_objects(eye, fwd, 24.0);

        // 2. Arazi voksellerine (12.5 cm hassasiyetli adım + 3 ikili aramayla milimetrik yüz tespiti) ışın taraması
        let mut terrain_hit: Option<(f32, glam::DVec3, glam::Vec3)> = None;
        let max_t = obj_hit.map_or(24.0f32, |(_, d, _)| d);
        let ray_step = 0.06f32;
        let mut t = 0.4f32;
        let mut prev_p = eye + fwd_d * 0.34;
        while t < max_t {
            let p = eye + fwd_d * t as f64;
            if self.world.is_solid_at_f64(p) {
                let mut air_p = prev_p;
                let mut solid_p = p;
                for _ in 0..3 {
                    let mid = (air_p + solid_p) * 0.5;
                    if self.world.is_solid_at_f64(mid) {
                        solid_p = mid;
                    } else {
                        air_p = mid;
                    }
                }
                let d = (air_p - solid_p).as_vec3();
                let n = if d.y.abs() >= d.x.abs() && d.y.abs() >= d.z.abs() {
                    glam::Vec3::new(0.0, d.y.signum(), 0.0)
                } else if d.x.abs() >= d.z.abs() {
                    glam::Vec3::new(d.x.signum(), 0.0, 0.0)
                } else {
                    glam::Vec3::new(0.0, 0.0, d.z.signum())
                };
                terrain_hit = Some((t, air_p, n));
                break;
            }
            prev_p = p;
            t += ray_step;
        }

        let place_pos = if let Some((_, air_p, norm)) = terrain_hit {
            let raw = air_p + norm.as_dvec3() * 0.01;
            let raw_cx = raw.x + (norm.x * he.x) as f64;
            let raw_cz = raw.z + (norm.z * he.z) as f64;
            let (cx, cz) = if is_cube {
                // Seçili ölçek (1.0 / 0.5 / 0.25 / 0.125 m) dünya ızgarasına milimetrik kilit!
                (
                    (raw_cx / step_d).floor() * step_d + half_d,
                    (raw_cz / step_d).floor() * step_d + half_d,
                )
            } else {
                (raw_cx, raw_cz)
            };

            let bottom_y = if norm.y < -0.5 {
                if is_grid_block {
                    // Tavan altına boşluk bırakmadan tam bitişik hizalama
                    (air_p.y / step_d).floor() * step_d
                } else {
                    (air_p.y / 0.125).floor() * 0.125 - (he.y * 2.0) as f64
                }
            } else if is_cube {
                let mut by = (raw.y / step_d).floor() * step_d;
                for _ in 0..8 {
                    if !self.world.is_solid_at(glam::Vec3::new(
                        cx as f32,
                        (by + half_d * 0.5) as f32,
                        cz as f32,
                    )) {
                        break;
                    }
                    by += step_d;
                }
                by
            } else {
                let mut by = (raw.y / 0.125).ceil() * 0.125;
                for _ in 0..16 {
                    if !self
                        .world
                        .is_solid_at(glam::Vec3::new(cx as f32, (by + 0.06) as f32, cz as f32))
                    {
                        break;
                    }
                    by += 0.125;
                }
                by
            };
            glam::DVec3::new(cx, bottom_y, cz)
        } else if let Some((idx, hit_dist, norm)) = obj_hit {
            let target = self.inventory.objects[idx];
            let hit_point = eye + fwd_d * hit_dist as f64;
            crate::inventory::InventoryState::snap_adjacent_to_object(
                &target,
                hit_point,
                norm,
                he,
                step_d,
                is_grid_block,
            )
        } else {
            return Err(PlaceBlockReason::NoTarget);
        };

        // Çakışma koruması: zaten dolu hücreye, arazi içine veya oyuncunun kendi gövdesine blok koyulmaz
        if self.inventory.overlaps_any(place_pos, he) || self.overlaps_terrain_voxels(place_pos, he)
        {
            return Err(PlaceBlockReason::BlockedBySolid);
        }
        if is_grid_block
            && crate::inventory::InventoryState::overlaps_player_aabb(
                self.player.feet_pos,
                place_pos,
                he,
            )
        {
            return Err(PlaceBlockReason::BlockedByPlayer);
        }

        Ok((place_pos, he))
    }

    pub(super) fn try_place_active_item(&mut self) {
        match self.compute_place_target_checked() {
            Ok((place_pos, _)) => {
                let Some(item) = self.inventory.active_item() else {
                    return;
                };
                let scale = if item.species_idx() == mirugeng_render::flora::SPECIES_OBJ_CUBE {
                    self.inventory.build_scale()
                } else {
                    1.0
                };
                let yaw = if item.species_idx() == mirugeng_render::flora::SPECIES_OBJ_CUBE {
                    0.0
                } else {
                    self.inventory.place_rot_steps as f32 * std::f32::consts::FRAC_PI_2
                };
                let cost = item.piece_cost_for_scale(scale);
                if !self.inventory.consume_item(item, cost) {
                    self.inventory.set_toast(format!(
                        "YETERSIZ: {} ({} PARCA GEREKLI)",
                        item.short_label(),
                        cost
                    ));
                    self.menu_dirty = true;
                    return;
                }
                self.inventory.place(item, place_pos, yaw, scale);
                self.audio.play(crate::audio::SoundId::BlockPlace);
                self.effects
                    .trigger_swing_styled(crate::drops::SwingStyle::PlaceBlock);
                self.menu_dirty = true;
            }
            Err(PlaceBlockReason::BlockedByPlayer) => {
                self.inventory.set_toast("OYUNCU GOVDESI ENGELLIYOR!");
                self.menu_dirty = true;
            }
            Err(PlaceBlockReason::NoTarget | PlaceBlockReason::BlockedBySolid) => {}
        }
    }
}
