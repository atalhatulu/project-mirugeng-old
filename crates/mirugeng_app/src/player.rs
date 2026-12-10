//! Oyuncu kontrolcüsü: yürüme, 3B çarpışma, klasik uçuş (`FLY`), Elytra süzülme (`GLIDE`) ve `Z` zoom.

use std::collections::HashSet;

use glam::{DVec3, Mat4, Vec3};
use mirugeng_voxel::{
    sample_landscape_height_m, EditableMicroWorld, LANDSCAPE_WATER_Y_M, MICRO_VOXEL_M,
};
use winit::keyboard::KeyCode;

const PLAYER_HEIGHT: f32 = 1.95;
const PLAYER_CROUCH_HEIGHT: f32 = 1.35;
const PLAYER_HALF_WIDTH: f32 = 0.36;
const PLAYER_EYE_HEIGHT: f32 = 1.75;
const PLAYER_CROUCH_EYE_HEIGHT: f32 = 1.15;
const PLAYER_STEP_HEIGHT: f32 = 0.38;
const GRAVITY: f32 = -20.0;
const JUMP_VELOCITY: f32 = 7.6;
const BASE_FOV_DEG: f32 = 68.0;
const ZOOM_FOV_DEG: f32 = 18.0;

pub struct PlayerController {
    pub feet_pos: DVec3,
    pub vel_y: f32,
    pub glide_vel: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub yaw_rate: f32,
    pub fov_y_radians: f32,
    pub look_sensitivity: f32,
    pub grounded: bool,
    pub fly_mode: bool,
    pub glide_mode: bool,
    pub crouching: bool,
    pub eye_height: f32,
    pub fly_speed_mult: f32,
    pub fly_ramp: f32,
    pub last_fly_speed_mps: f32,
    bob_phase: f32,
    bob_amp: f32,
    water_bob_phase: f32,
    water_vel: Vec3,
    landing_dip: f32,
    step_smooth_y: f32,
    water_splash_timer: f32,
    coyote_timer: f32,
    was_grounded: bool,
    was_in_water: bool,
    prev_vel_y: f32,
}

impl PlayerController {
    pub fn new(feet_pos: Vec3, look_target: Vec3) -> Self {
        let eye = feet_pos + Vec3::Y * PLAYER_EYE_HEIGHT;
        let dir = (look_target - eye).normalize_or_zero();
        let pitch = dir.y.clamp(-0.99, 0.99).asin();
        let yaw = dir.z.atan2(dir.x);
        Self {
            feet_pos: feet_pos.as_dvec3(),
            vel_y: 0.0,
            glide_vel: Vec3::ZERO,
            yaw,
            pitch,
            roll: 0.0,
            yaw_rate: 0.0,
            fov_y_radians: BASE_FOV_DEG.to_radians(),
            look_sensitivity: 0.0026,
            grounded: false,
            fly_mode: false,
            glide_mode: false,
            crouching: false,
            eye_height: PLAYER_EYE_HEIGHT,
            fly_speed_mult: 1.0,
            fly_ramp: 1.0,
            last_fly_speed_mps: 60.0,
            bob_phase: 0.0,
            bob_amp: 0.0,
            water_bob_phase: 0.0,
            water_vel: Vec3::ZERO,
            landing_dip: 0.0,
            step_smooth_y: 0.0,
            water_splash_timer: 0.0,
            coyote_timer: 0.0,
            was_grounded: false,
            was_in_water: false,
            prev_vel_y: 0.0,
        }
    }

    pub fn adjust_fly_speed(&mut self, notches: f32) {
        self.fly_speed_mult = (self.fly_speed_mult * 1.45f32.powf(notches)).clamp(0.1, 50_000.0);
    }

    pub fn toggle_glide(&mut self) {
        if self.glide_mode {
            self.glide_mode = false;
            self.vel_y = self.glide_vel.y.clamp(-18.0, 12.0);
        } else {
            self.glide_mode = true;
            self.fly_mode = false;
            self.grounded = false;
            self.crouching = false;
            let (forward, _, _) = self.basis();
            let init_speed = self.glide_vel.length().max(24.0);
            self.glide_vel = forward * init_speed;
            if self.feet_pos.y < (LANDSCAPE_WATER_Y_M + 1.0) as f64 {
                self.feet_pos.y += 1.5;
            }
        }
    }

    #[inline]
    #[allow(dead_code)]
    pub fn water_splash_intensity(&self) -> f32 {
        (self.water_splash_timer / 0.45).clamp(0.0, 1.0)
    }

    #[inline]
    pub fn bob_phase(&self) -> f32 {
        self.bob_phase
    }

    #[inline]
    pub fn is_in_water(&self) -> bool {
        self.was_in_water
    }

    #[inline]
    pub fn eye_position_f64(&self) -> DVec3 {
        let zoom_damp = (1.0 / self.zoom_factor().max(1.0)).clamp(0.15, 1.0);
        let bob_y = self.bob_amp * self.bob_phase.sin() * zoom_damp;
        let splash_y = if self.water_splash_timer > 0.0 {
            let t = 1.0 - (self.water_splash_timer / 0.45).clamp(0.0, 1.0);
            -(t * std::f32::consts::PI).sin() * 0.06 * (1.0 - t)
        } else {
            0.0
        };
        let cam_offset_y =
            (self.eye_height + bob_y + self.landing_dip + self.step_smooth_y + splash_y).max(0.35);
        self.feet_pos + DVec3::new(0.0, cam_offset_y as f64, 0.0)
    }

    #[inline]
    pub fn eye_position(&self) -> Vec3 {
        self.eye_position_f64().as_vec3()
    }

    #[inline]
    pub fn feet_position_f32(&self) -> Vec3 {
        self.feet_pos.as_vec3()
    }

    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let fwd_flat = Vec3::new(cy, 0.0, sy);
        let base_right = fwd_flat.cross(Vec3::Y).normalize();
        let forward = Vec3::new(cy * cp, sp, sy * cp).normalize();
        let base_up = base_right.cross(forward).normalize();
        let (sr, cr) = self.roll.sin_cos();
        let right = base_right * cr + base_up * sr;
        let up = base_up * cr - base_right * sr;
        (forward, right, up)
    }

    /// Kamera-merkezli (RTE / Floating Origin) projeksiyon: kamera her zaman (0, 0, 0) noktasındadır.
    /// 2.600 km yörüngede ve yüzlerce km uzakta bile 0 kayan nokta titremesi ve tam 24-bit hassasiyet!
    /// `z_near` deniz seviyesine değil YERDEN YÜKSEKLİĞE (`eye_y - ground_y`) bağlıdır;
    /// böylece 800..3000 m dağ tepesinde yürürken taş/duvar içine girip yer altını göstermez!
    pub fn view_proj(&self, aspect: f32, ground_y: f32) -> (Mat4, Mat4) {
        let eye_y = self.eye_position_f64().y as f32;
        let alt_agl = (eye_y - ground_y).max(0.0);
        let (forward, _, up) = self.basis();
        let view = Mat4::look_to_rh(Vec3::ZERO, forward, up);
        // 0.10 m yakın düzlem köşe mesafesi (~0.17 m) < PLAYER_HALF_WIDTH (0.36 m) -> taş/duvar içi kesilme 0!
        let z_near = (0.10 + (alt_agl - 400.0).max(0.0) * 0.002).min(250.0);
        let z_far = (110_000.0 + eye_y.max(0.0) * 12.0).min(25_000_000.0);
        let mut proj = Mat4::perspective_rh(self.fov_y_radians, aspect.max(0.1), z_near, z_far);
        proj.y_axis.y *= -1.0; // Vulkan NDC Y-down
        let vp = proj * view;
        (vp, vp.inverse())
    }

    pub fn zoom_factor(&self) -> f32 {
        BASE_FOV_DEG.to_radians() / self.fov_y_radians.max(0.05)
    }

    pub fn rotate(&mut self, dx: f32, dy: f32) {
        let zoom_scale = (self.fov_y_radians / BASE_FOV_DEG.to_radians()).clamp(0.22, 1.0);
        let sens = self.look_sensitivity * zoom_scale;
        let dyaw = dx * sens;
        self.yaw += dyaw;
        self.yaw_rate = (self.yaw_rate + dyaw * 9.0).clamp(-3.5, 3.5);
        self.pitch = (self.pitch - dy * sens).clamp(-1.48, 1.48);
    }

    #[inline]
    fn current_height(&self) -> f32 {
        if self.crouching {
            PLAYER_CROUCH_HEIGHT
        } else {
            PLAYER_HEIGHT
        }
    }

    fn collides<F: Fn(DVec3) -> bool>(is_solid: &F, feet: DVec3, height: f32) -> bool {
        let r = PLAYER_HALF_WIDTH as f64;
        let h_steps = [0.06f64, (height * 0.35) as f64, (height * 0.68) as f64, (height - 0.05) as f64];
        let offsets = [
            (0.0, 0.0),
            (r, 0.0),
            (-r, 0.0),
            (0.0, r),
            (0.0, -r),
            (r * 0.7, r * 0.7),
            (-r * 0.7, r * 0.7),
            (r * 0.7, -r * 0.7),
            (-r * 0.7, -r * 0.7),
        ];
        for &h in &h_steps {
            let y = feet.y + h;
            for &(ox, oz) in &offsets {
                if is_solid(DVec3::new(feet.x + ox, y, feet.z + oz)) {
                    return true;
                }
            }
        }
        false
    }

    fn try_move_axis<F: Fn(DVec3) -> bool>(&mut self, is_solid: &F, dx: f32, dz: f32) {
        if dx.abs() < 1e-6 && dz.abs() < 1e-6 {
            return;
        }
        let h = self.current_height();
        let cand = DVec3::new(
            self.feet_pos.x + dx as f64,
            self.feet_pos.y,
            self.feet_pos.z + dz as f64,
        );
        if !Self::collides(is_solid, cand, h) {
            self.feet_pos = cand;
            return;
        }
        if self.grounded {
            for step in 1..=3 {
                let lift = step as f32 * MICRO_VOXEL_M;
                if lift > PLAYER_STEP_HEIGHT {
                    break;
                }
                let stepped = DVec3::new(cand.x, cand.y + lift as f64, cand.z);
                if !Self::collides(is_solid, stepped, h) {
                    self.feet_pos = stepped;
                    // 12.5 cm basamak çıkarken kamera aniden zıplamasın; yumuşakça süzülsün!
                    self.step_smooth_y = (self.step_smooth_y - lift).clamp(-0.55, 0.55);
                    return;
                }
            }
        }
    }

    #[allow(dead_code)]
    pub fn update(&mut self, dt: f32, keys: &HashSet<KeyCode>, world: &EditableMicroWorld) {
        let seed = world.seed();
        self.update_with_terrain_queries_f64(
            dt,
            keys,
            |p| world.is_solid_at_f64(p),
            |p| world.is_water_at(p),
            |x, z| sample_landscape_height_m(x, z, seed),
        );
    }

    #[cfg(test)]
    pub fn update_with_queries<F: Fn(Vec3) -> bool, W: Fn(Vec3) -> bool>(
        &mut self,
        dt: f32,
        keys: &HashSet<KeyCode>,
        is_solid: F,
        is_water: W,
    ) {
        self.update_with_terrain_queries(
            dt,
            keys,
            is_solid,
            is_water,
            |_, _| LANDSCAPE_WATER_Y_M,
        );
    }

    #[allow(dead_code)]
    pub fn update_with_terrain_queries<
        F: Fn(Vec3) -> bool,
        W: Fn(Vec3) -> bool,
        H: Fn(f32, f32) -> f32,
    >(
        &mut self,
        dt: f32,
        keys: &HashSet<KeyCode>,
        is_solid: F,
        is_water: W,
        sample_height: H,
    ) {
        self.update_with_terrain_queries_f64(
            dt,
            keys,
            |p| is_solid(p.as_vec3()),
            is_water,
            sample_height,
        );
    }

    pub fn update_with_terrain_queries_f64<
        F: Fn(DVec3) -> bool,
        W: Fn(Vec3) -> bool,
        H: Fn(f32, f32) -> f32,
    >(
        &mut self,
        dt: f32,
        keys: &HashSet<KeyCode>,
        is_solid: F,
        is_water: W,
        sample_height: H,
    ) {
        let speed_fov_bonus = if self.glide_mode {
            ((self.glide_vel.length() - 22.0).max(0.0) * 0.24).clamp(0.0, 18.0)
        } else {
            0.0
        };
        let target_fov = if keys.contains(&KeyCode::KeyZ) {
            ZOOM_FOV_DEG.to_radians()
        } else {
            (BASE_FOV_DEG + speed_fov_bonus).to_radians()
        };
        self.fov_y_radians += (target_fov - self.fov_y_radians) * (dt * 10.0).min(1.0);

        self.landing_dip += (0.0 - self.landing_dip) * (dt * 12.0).min(1.0);
        self.step_smooth_y *= (-dt * 18.0).exp();
        if self.step_smooth_y.abs() < 1e-4 {
            self.step_smooth_y = 0.0;
        }
        if self.water_splash_timer > 0.0 {
            self.water_splash_timer = (self.water_splash_timer - dt).max(0.0);
        }

        if self.glide_mode {
            self.bob_amp += (0.0 - self.bob_amp) * (dt * 12.0).min(1.0);
            self.was_grounded = false;
            self.was_in_water = false;
            self.water_vel = Vec3::ZERO;
            self.update_glide(dt, keys, &is_solid);
            return;
        }

        self.roll += (0.0 - self.roll) * (dt * 10.0).min(1.0);
        self.yaw_rate *= (-dt * 12.0).exp();

        let (forward, right, _) = self.basis();
        if self.fly_mode {
            self.bob_amp += (0.0 - self.bob_amp) * (dt * 12.0).min(1.0);
            self.was_grounded = false;
            self.was_in_water = false;
            self.water_vel = Vec3::ZERO;
            self.crouching = false;
            self.eye_height += (PLAYER_EYE_HEIGHT - self.eye_height) * (dt * 12.0).min(1.0);
            let mut m = Vec3::ZERO;
            if keys.contains(&KeyCode::KeyW) {
                m += forward;
            }
            if keys.contains(&KeyCode::KeyS) {
                m -= forward;
            }
            if keys.contains(&KeyCode::KeyD) {
                m += right;
            }
            if keys.contains(&KeyCode::KeyA) {
                m -= right;
            }
            if keys.contains(&KeyCode::Space) {
                m += Vec3::Y;
            }
            if keys.contains(&KeyCode::ControlLeft) || keys.contains(&KeyCode::ControlRight) {
                m -= Vec3::Y;
            }
            let boost =
                keys.contains(&KeyCode::ShiftLeft) || keys.contains(&KeyCode::ShiftRight);
            // İrtifaya uyarlanan + uçtukça ivmelenen + fare tekerleğiyle ayarlanan yörünge uçuş sistemi!
            let alt_above = (self.feet_pos.y as f32 - 600.0).max(0.0);
            let alt_mult = (1.0 + alt_above / 180.0).min(25_000.0);
            let base_speed = if boost { 240.0 } else { 60.0 };
            if m.length_squared() > 0.0 {
                self.fly_ramp = (self.fly_ramp + dt * 1.65 * self.fly_ramp.sqrt()).min(16.0);
                let speed = (base_speed * self.fly_speed_mult * self.fly_ramp * alt_mult)
                    .min(2_500_000.0);
                self.last_fly_speed_mps = speed;
                self.feet_pos += m.normalize().as_dvec3() * (speed as f64 * dt as f64);
            } else {
                self.fly_ramp = 1.0;
                self.last_fly_speed_mps =
                    (base_speed * self.fly_speed_mult * alt_mult).min(2_500_000.0);
            }
            self.vel_y = 0.0;
            self.grounded = false;
            return;
        }

        let feet_v = self.feet_pos.as_vec3();
        const SUBMERSION_SAMPLES: usize = 8;
        let mut water_hits = 0usize;
        for i in 0..SUBMERSION_SAMPLES {
            let frac = (i as f32 + 0.5) / SUBMERSION_SAMPLES as f32;
            if is_water(Vec3::new(feet_v.x, feet_v.y + PLAYER_HEIGHT * frac, feet_v.z)) {
                water_hits += 1;
            }
        }
        let submersion = water_hits as f32 / SUBMERSION_SAMPLES as f32;
        let in_water = submersion >= 0.375;
        if in_water {
            if !self.was_in_water {
                let impact_v = self.vel_y.min(self.prev_vel_y);
                if impact_v < -1.5 {
                    self.landing_dip = (impact_v * 0.022).clamp(-0.26, -0.05);
                    self.water_splash_timer = 0.45;
                } else {
                    self.water_splash_timer = 0.28;
                }
                self.vel_y *= 0.42;
                self.water_vel = Vec3::ZERO;
            }
            self.was_in_water = true;
            self.was_grounded = false;
            self.coyote_timer = 0.0;
            self.water_bob_phase = (self.water_bob_phase + dt * 2.4) % std::f32::consts::TAU;

            // Gerçekçi su içi fiziği: Arşimet kaldırma kuvveti, doğal su direnci, dalış/çıkış ve nehir akıntısı
            self.crouching = false;
            self.eye_height += (PLAYER_EYE_HEIGHT - self.eye_height) * (dt * 10.0).min(1.0);
            let mut swim = Vec3::ZERO;
            if keys.contains(&KeyCode::KeyW) {
                swim += forward;
            }
            if keys.contains(&KeyCode::KeyS) {
                swim -= forward;
            }
            if keys.contains(&KeyCode::KeyD) {
                swim += right;
            }
            if keys.contains(&KeyCode::KeyA) {
                swim -= right;
            }
            let sprint = keys.contains(&KeyCode::ShiftLeft) || keys.contains(&KeyCode::ShiftRight);
            let swim_speed = if sprint { 9.8 } else { 5.6 };
            let horiz = Vec3::new(swim.x, 0.0, swim.z);
            let swim_horiz = if horiz.length_squared() > 0.0 {
                horiz.normalize() * swim_speed
            } else {
                Vec3::ZERO
            };

            // Yüksek rakımlı nehir/şelale akıntısı: yerel arazi eğimini (dh/dx, dh/dz) örnekleyip yokuş aşağı sürükle
            let mut flow_horiz = Vec3::ZERO;
            let mut waterfall_down_pull = 0.0f32;
            if self.feet_pos.y as f32 > LANDSCAPE_WATER_Y_M + 1.5 {
                const GRAD_EPS: f32 = 1.5;
                let dh_dx = (sample_height(feet_v.x + GRAD_EPS, feet_v.z)
                    - sample_height(feet_v.x - GRAD_EPS, feet_v.z))
                    / (2.0 * GRAD_EPS);
                let dh_dz = (sample_height(feet_v.x, feet_v.z + GRAD_EPS)
                    - sample_height(feet_v.x, feet_v.z - GRAD_EPS))
                    / (2.0 * GRAD_EPS);
                let slope = (dh_dx * dh_dx + dh_dz * dh_dz).sqrt();
                if slope > 0.02 {
                    let flow_speed =
                        (slope * 10.0).clamp(0.0, 7.5) * submersion.clamp(0.4, 1.0);
                    flow_horiz =
                        Vec3::new((-dh_dx / slope) * flow_speed, 0.0, (-dh_dz / slope) * flow_speed);
                    if slope > 0.65 {
                        waterfall_down_pull = (slope - 0.65).min(1.5) * 4.0;
                    }
                }
            }

            // Doğal su direnci ve ivmelenme (tuş bırakıldığında yumuşakça süzülüp yavaşlar)
            let target_horiz = swim_horiz + flow_horiz;
            if target_horiz.length_squared() > 1e-4 {
                let blend = 1.0 - (-6.5 * dt).exp();
                self.water_vel += (target_horiz - self.water_vel) * blend;
            } else {
                self.water_vel *= (-3.4 * dt).exp();
            }

            let ascending = keys.contains(&KeyCode::Space);
            let diving =
                keys.contains(&KeyCode::ControlLeft) || keys.contains(&KeyCode::ControlRight);
            let near_surface = submersion <= 0.875;

            // Kaldırma kuvveti: ~0.66 batmada dengede kalır, yüzeyde yumuşak dalga salınımı yapar, tam batmada yüzeye çıkarır
            let surface_bob = if near_surface && !ascending && !diving {
                self.water_bob_phase.sin() * 1.15
            } else {
                0.0
            };
            let buoyancy_accel = (submersion - 0.62) * 18.0 + surface_bob;
            let mut vert_accel = buoyancy_accel - 0.8;
            if !ascending {
                vert_accel -= waterfall_down_pull;
            }
            if ascending {
                // Yüzeye yakınken zıplayarak kıyıya/havaya çıkabilme desteği
                let at_surface = !is_water(Vec3::new(feet_v.x, feet_v.y + PLAYER_HEIGHT * 0.9, feet_v.z));
                vert_accel += if at_surface { 28.0 } else { 20.0 };
            }
            if diving {
                vert_accel -= 22.0;
            }
            let vert_drive = swim.y * swim_speed * 1.6;
            self.vel_y = (self.vel_y + (vert_accel + vert_drive) * dt) * (-3.8 * dt).exp();
            self.vel_y = self.vel_y.clamp(-10.5, 9.5);

            // Yüzeyde yüzerken hafif su salınımı kamera hissi
            let target_water_bob = if near_surface && !ascending && !diving {
                0.024
            } else {
                0.0
            };
            self.bob_amp += (target_water_bob - self.bob_amp) * (dt * 6.0).min(1.0);
            self.bob_phase = self.water_bob_phase;

            let move_v = Vec3::new(self.water_vel.x, self.vel_y, self.water_vel.z);
            let h = PLAYER_HEIGHT;
            let substeps = ((dt * 60.0).ceil() as u32).clamp(1, 4);
            let sub_dt = dt / substeps as f32;
            for _ in 0..substeps {
                self.try_move_axis(&is_solid, move_v.x * sub_dt, 0.0);
                self.try_move_axis(&is_solid, 0.0, move_v.z * sub_dt);
                let next_y = DVec3::new(
                    self.feet_pos.x,
                    self.feet_pos.y + (move_v.y * sub_dt) as f64,
                    self.feet_pos.z,
                );
                if !Self::collides(&is_solid, next_y, h) {
                    self.feet_pos = next_y;
                    self.grounded = false;
                } else {
                    if move_v.y < 0.0 {
                        self.grounded = true;
                    }
                    self.vel_y = 0.0;
                }
            }
            self.prev_vel_y = self.vel_y;
            return;
        }
        self.was_in_water = false;
        self.water_vel = Vec3::ZERO;

        let wants_crouch =
            keys.contains(&KeyCode::ControlLeft) || keys.contains(&KeyCode::ControlRight);
        if wants_crouch {
            self.crouching = true;
        } else if self.crouching && !Self::collides(&is_solid, self.feet_pos, PLAYER_HEIGHT) {
            self.crouching = false;
        }
        let target_eye = if self.crouching {
            PLAYER_CROUCH_EYE_HEIGHT
        } else {
            PLAYER_EYE_HEIGHT
        };
        self.eye_height += (target_eye - self.eye_height) * (dt * 14.0).min(1.0);

        let (sy, cy) = self.yaw.sin_cos();
        let fwd_flat = Vec3::new(cy, 0.0, sy);
        let right_flat = fwd_flat.cross(Vec3::Y).normalize();
        let mut wish = Vec3::ZERO;
        if keys.contains(&KeyCode::KeyW) {
            wish += fwd_flat;
        }
        if keys.contains(&KeyCode::KeyS) {
            wish -= fwd_flat;
        }
        if keys.contains(&KeyCode::KeyD) {
            wish += right_flat;
        }
        if keys.contains(&KeyCode::KeyA) {
            wish -= right_flat;
        }
        let sprint = !self.crouching
            && (keys.contains(&KeyCode::ShiftLeft) || keys.contains(&KeyCode::ShiftRight));
        let speed = if self.crouching {
            2.6
        } else if sprint {
            9.5
        } else {
            5.0
        };
        let horiz = if wish.length_squared() > 0.0 {
            wish.normalize() * speed
        } else {
            Vec3::ZERO
        };

        if self.grounded {
            self.coyote_timer = 0.11;
        } else {
            self.coyote_timer = (self.coyote_timer - dt).max(0.0);
        }

        let started_grounded = self.grounded;
        let mut jumped = false;
        if (self.grounded || self.coyote_timer > 0.0) && keys.contains(&KeyCode::Space) {
            self.vel_y = JUMP_VELOCITY;
            self.grounded = false;
            self.coyote_timer = 0.0;
            jumped = true;
        }
        self.prev_vel_y = self.vel_y;
        self.vel_y = (self.vel_y + GRAVITY * dt).max(-30.0);

        let substeps = ((dt * 60.0).ceil() as u32).clamp(1, 4);
        let sub_dt = dt / substeps as f32;
        let h = self.current_height();

        for _ in 0..substeps {
            self.try_move_axis(&is_solid, horiz.x * sub_dt, 0.0);
            self.try_move_axis(&is_solid, 0.0, horiz.z * sub_dt);

            let next_y = DVec3::new(
                self.feet_pos.x,
                self.feet_pos.y + (self.vel_y * sub_dt) as f64,
                self.feet_pos.z,
            );
            if !Self::collides(&is_solid, next_y, h) {
                self.feet_pos = next_y;
                self.grounded = false;
            } else {
                if self.vel_y < 0.0 {
                    self.grounded = true;
                }
                self.vel_y = 0.0;
            }
        }

        // Küçük 12.5 cm basamaklardan aşağı inerken zemine yapışık kal (mikro-düşüş & zıplama SIFIR!)
        if started_grounded && !jumped && !self.grounded && self.vel_y <= 0.0 {
            let start_y = self.feet_pos.y;
            let probe_step = (MICRO_VOXEL_M * 0.5) as f64;
            let max_drop = PLAYER_STEP_HEIGHT as f64;
            let mut drop = probe_step;
            let mut last_free_y = start_y;
            while drop <= max_drop + 1e-4 {
                let test = DVec3::new(self.feet_pos.x, start_y - drop, self.feet_pos.z);
                if Self::collides(&is_solid, test, h) {
                    let actual_drop = (start_y - last_free_y) as f32;
                    self.feet_pos.y = last_free_y;
                    self.grounded = true;
                    self.vel_y = 0.0;
                    if actual_drop > 0.001 {
                        self.step_smooth_y =
                            (self.step_smooth_y + actual_drop).clamp(-0.55, 0.55);
                    }
                    break;
                }
                last_free_y = test.y;
                drop += probe_step;
            }
        }

        if !self.was_grounded && self.grounded && self.prev_vel_y < -2.5 {
            self.landing_dip = (self.prev_vel_y * 0.018).clamp(-0.24, -0.04);
        }
        self.was_grounded = self.grounded;

        let moving_on_ground = self.grounded && horiz.length_squared() > 0.25;
        let (target_bob_amp, bob_freq) = if !moving_on_ground {
            (0.0, 0.0)
        } else if self.crouching {
            (0.018, 7.0)
        } else if sprint {
            (0.056, 13.5)
        } else {
            (0.034, 9.5)
        };
        self.bob_amp += (target_bob_amp - self.bob_amp) * (dt * 12.0).min(1.0);
        if moving_on_ground {
            self.bob_phase = (self.bob_phase + bob_freq * dt) % (std::f32::consts::TAU * 64.0);
        }
    }

    fn update_glide<F: Fn(DVec3) -> bool>(&mut self, dt: f32, keys: &HashSet<KeyCode>, is_solid: &F) {
        self.crouching = false;
        self.eye_height += (PLAYER_EYE_HEIGHT - self.eye_height) * (dt * 12.0).min(1.0);

        let mut steer_input = 0.0f32;
        if keys.contains(&KeyCode::KeyA) {
            steer_input -= 1.0;
        }
        if keys.contains(&KeyCode::KeyD) {
            steer_input += 1.0;
        }
        if steer_input.abs() > 0.01 {
            self.yaw += steer_input * 1.45 * dt;
        }

        let target_roll =
            ((self.yaw_rate * 0.36 + steer_input * 0.42).clamp(-0.46, 0.46)) * -1.0;
        self.roll += (target_roll - self.roll) * (dt * 7.5).min(1.0);
        self.yaw_rate *= (-dt * 10.0).exp();

        let (forward, _, _) = self.basis();
        let horiz_fwd = Vec3::new(forward.x, 0.0, forward.z).normalize_or_zero();
        let pitch_sin = forward.y;
        let cos_pitch = (1.0 - pitch_sin * pitch_sin).max(0.0).sqrt();

        let lift = cos_pitch * cos_pitch * 15.5;
        self.glide_vel.y += (-16.5 + lift) * dt;

        if pitch_sin < -0.05 {
            let dive_gain = (-pitch_sin) * 28.0 * dt;
            self.glide_vel += horiz_fwd * dive_gain;
        } else if pitch_sin > 0.08 {
            let h_speed = Vec3::new(self.glide_vel.x, 0.0, self.glide_vel.z).length();
            let climb = pitch_sin * h_speed * 0.58 * dt;
            self.glide_vel.y += climb;
            self.glide_vel.x *= (1.0 - pitch_sin * 0.35 * dt).max(0.5);
            self.glide_vel.z *= (1.0 - pitch_sin * 0.35 * dt).max(0.5);
        }

        let boosting = keys.contains(&KeyCode::ShiftLeft) || keys.contains(&KeyCode::ShiftRight);
        if boosting {
            self.glide_vel += forward * 42.0 * dt;
        } else if keys.contains(&KeyCode::KeyW) {
            self.glide_vel += forward * 10.0 * dt;
        } else if keys.contains(&KeyCode::KeyS) {
            self.glide_vel *= (-dt * 2.2).exp();
        }

        let speed = self.glide_vel.length().clamp(8.0, 96.0);
        let aligned = forward * speed;
        self.glide_vel = self.glide_vel.lerp(aligned, (dt * 3.2).min(1.0));
        self.glide_vel *= (-dt * 0.14).exp();

        let substeps = ((dt * 60.0).ceil() as u32).clamp(1, 4);
        let sub_dt = dt / substeps as f32;
        let h = PLAYER_HEIGHT;
        for _ in 0..substeps {
            let next_pos = self.feet_pos + self.glide_vel.as_dvec3() * sub_dt as f64;
            if !Self::collides(is_solid, next_pos, h) {
                self.feet_pos = next_pos;
            } else {
                self.glide_mode = false;
                self.grounded = true;
                self.vel_y = 0.0;
                self.glide_vel = Vec3::ZERO;
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_head_bob_landing_dip_and_water_entry() {
        let mut p = PlayerController::new(Vec3::new(0.0, 70.0, 0.0), Vec3::new(10.0, 70.0, 0.0));
        let mut keys = HashSet::new();
        let flat_ground = |pos: Vec3| pos.y < 70.0;
        let no_water = |_pos: Vec3| false;

        // Settle onto ground
        for _ in 0..15 {
            p.update_with_queries(1.0 / 60.0, &keys, flat_ground, no_water);
        }
        assert!(p.grounded);
        let rest_eye_y = p.eye_position().y;

        // Walk forward -> head bob should become non-zero
        keys.insert(KeyCode::KeyW);
        let mut max_delta = 0.0f32;
        for _ in 0..30 {
            p.update_with_queries(1.0 / 60.0, &keys, flat_ground, no_water);
            max_delta = max_delta.max((p.eye_position().y - rest_eye_y).abs());
        }
        assert!(max_delta > 0.005, "expected walking head-bob, got {max_delta}");

        // Fall from height -> landing dip should be negative on impact
        keys.clear();
        p.feet_pos.y = 78.0;
        p.grounded = false;
        p.was_grounded = false;
        p.vel_y = -10.0;
        for _ in 0..80 {
            p.update_with_queries(1.0 / 60.0, &keys, flat_ground, no_water);
            if p.grounded {
                break;
            }
        }
        assert!(p.grounded);
        assert!(p.landing_dip < -0.02, "expected landing dip, got {}", p.landing_dip);

        // Water entry -> splash timer & velocity damping
        p.feet_pos.y = 66.0;
        p.grounded = false;
        p.vel_y = -8.0;
        let deep_water = |pos: Vec3| pos.y < 64.0;
        for _ in 0..30 {
            p.update_with_queries(1.0 / 60.0, &keys, |_p| false, deep_water);
        }
        assert!(p.water_splash_intensity() > 0.0);
    }

    #[test]
    fn test_water_buoyancy_bobbing_and_dive_ascend_controls() {
        let mut p = PlayerController::new(Vec3::new(0.0, 56.0, 0.0), Vec3::new(10.0, 56.0, 0.0));
        let mut keys = HashSet::new();
        let no_solid = |_pos: Vec3| false;
        let sea_water = |pos: Vec3| pos.y < LANDSCAPE_WATER_Y_M;

        // Derin su altında tuşsuz -> pozitif kaldırma kuvveti oyuncuyu yukarı (yüzeye) itmeli
        let start_y = p.feet_pos.y;
        for _ in 0..60 {
            p.update_with_queries(1.0 / 60.0, &keys, no_solid, sea_water);
        }
        assert!(
            p.feet_pos.y > start_y + 0.5,
            "Derin su altinda kaldirma kuvveti oyuncuyu yukari itmeli: start={start_y}, end={}",
            p.feet_pos.y
        );

        // Yüzey dengesinde yüzerken batmamalı ve hafif yüzey salınımı oluşmalı
        p.feet_pos.y = (LANDSCAPE_WATER_Y_M - 1.2) as f64;
        p.vel_y = 0.0;
        let mut min_y = f64::MAX;
        let mut max_y = f64::MIN;
        for _ in 0..180 {
            p.update_with_queries(1.0 / 60.0, &keys, no_solid, sea_water);
            min_y = min_y.min(p.feet_pos.y);
            max_y = max_y.max(p.feet_pos.y);
        }
        assert!(
            p.feet_pos.y > (LANDSCAPE_WATER_Y_M - 2.0) as f64
                && p.feet_pos.y < LANDSCAPE_WATER_Y_M as f64,
            "Yuzeyde dengede kalmali, feet_y={}",
            p.feet_pos.y
        );
        assert!(
            (max_y - min_y) > 0.01,
            "Yuzeyde yumusak kaldirma salinimi olmali, delta={}",
            max_y - min_y
        );

        // Ctrl ile dalış -> aşağı inmeli
        let before_dive_y = p.feet_pos.y;
        keys.insert(KeyCode::ControlLeft);
        for _ in 0..45 {
            p.update_with_queries(1.0 / 60.0, &keys, no_solid, sea_water);
        }
        assert!(
            p.feet_pos.y < before_dive_y - 1.0,
            "Ctrl ile dalis asagi inmeli: before={before_dive_y}, after={}",
            p.feet_pos.y
        );

        // Space ile yüzeye çıkış -> yukarı çıkmalı
        keys.clear();
        keys.insert(KeyCode::Space);
        let before_ascend_y = p.feet_pos.y;
        for _ in 0..45 {
            p.update_with_queries(1.0 / 60.0, &keys, no_solid, sea_water);
        }
        assert!(
            p.feet_pos.y > before_ascend_y + 1.0,
            "Space ile cikis yukari cikmali: before={before_ascend_y}, after={}",
            p.feet_pos.y
        );
    }

    #[test]
    fn test_elevated_river_current_pushes_player_downstream() {
        let keys = HashSet::new();
        let no_solid = |_pos: Vec3| false;
        // +X yönünde eğimli vadi (dh/dx = -0.4 -> akıntı +X yönünde itmeli)
        let sloped_terrain = |x: f32, _z: f32| 100.0 - x * 0.4;

        // 1. Yüksek nehir suyu (y = 100 m > LANDSCAPE_WATER_Y_M + 1.5): tuşa basmadan +X yönüne sürüklenmeli
        let mut river_p =
            PlayerController::new(Vec3::new(0.0, 100.0, 0.0), Vec3::new(0.0, 100.0, 10.0));
        let river_water = |pos: Vec3| pos.y < 102.0;
        for _ in 0..60 {
            river_p.update_with_terrain_queries(
                1.0 / 60.0,
                &keys,
                no_solid,
                river_water,
                sloped_terrain,
            );
        }
        assert!(
            river_p.feet_pos.x > 1.0,
            "Yuksek nehir akintisi oyuncuyu yokus asagi (+X) suruklemeli, x={}",
            river_p.feet_pos.x
        );
        assert!(
            river_p.feet_pos.z.abs() < 0.05,
            "Z yonunde egim yokken yan suruklenme olmamali, z={}",
            river_p.feet_pos.z
        );

        // 2. Deniz seviyesi suyu (y = 62.8 m <= LANDSCAPE_WATER_Y_M + 1.5): aynı eğimde akıntı itmemeli
        let mut sea_p =
            PlayerController::new(Vec3::new(0.0, 62.8, 0.0), Vec3::new(0.0, 62.8, 10.0));
        let sea_water = |pos: Vec3| pos.y < LANDSCAPE_WATER_Y_M;
        for _ in 0..60 {
            sea_p.update_with_terrain_queries(
                1.0 / 60.0,
                &keys,
                no_solid,
                sea_water,
                sloped_terrain,
            );
        }
        assert!(
            sea_p.feet_pos.x.abs() < 1e-3,
            "Deniz seviyesinde nehir akintisi uygulanmamali, x={}",
            sea_p.feet_pos.x
        );
    }
}
