#version 460

#include "voxel_common.glsl"

// Yumuşak/ yuvarlak voksel normali: hücre içinde kenara yaklaştıkça yüzey normalini
// komşu yan yüze doğru döndürür. Keskin 90° küp köşeleri görünmez olur, küpler yastık gibi yuvarlanır.
// `geo_n_local`: yerel 6 yönlü yüz normali, `cell_f`: hücre içi [0,1] koordinatı.
vec3 voxel_round_offset(vec3 geo_n_local, vec3 cell_f, float rb) {
    vec3 an = abs(geo_n_local);
    vec3 off = vec3(0.0);
    if (an.x > 0.5) {
        float ey = min(cell_f.y, 1.0 - cell_f.y);
        float ez = min(cell_f.z, 1.0 - cell_f.z);
        off.y = sign(cell_f.y - 0.5) * sqrt(max(0.0, 1.0 - (ey / rb) * (ey / rb)));
        off.z = sign(cell_f.z - 0.5) * sqrt(max(0.0, 1.0 - (ez / rb) * (ez / rb)));
    } else if (an.y > 0.5) {
        float ex = min(cell_f.x, 1.0 - cell_f.x);
        float ez = min(cell_f.z, 1.0 - cell_f.z);
        off.x = sign(cell_f.x - 0.5) * sqrt(max(0.0, 1.0 - (ex / rb) * (ex / rb)));
        off.z = sign(cell_f.z - 0.5) * sqrt(max(0.0, 1.0 - (ez / rb) * (ez / rb)));
    } else {
        float ex = min(cell_f.x, 1.0 - cell_f.x);
        float ey = min(cell_f.y, 1.0 - cell_f.y);
        off.x = sign(cell_f.x - 0.5) * sqrt(max(0.0, 1.0 - (ex / rb) * (ex / rb)));
        off.y = sign(cell_f.y - 0.5) * sqrt(max(0.0, 1.0 - (ey / rb) * (ey / rb)));
    }
    return off;
}

void main() {
    // F2 tel kafes: sabit dünya tek renk; pasif/uyuyan fizik cisimleri sabit camgöbeği;
    // hareket eden/aktif fizik cisimleri yeşil yanıp söner.
    if (scene.screen_hud_params.w > 0.5) {
        bool wf_phys = (v_flags & (1u << 19u)) != 0u;
        bool wf_active = (v_flags & (1u << 22u)) != 0u;
        float wf_time = scene.cam_pos_time.w;
        if (wf_active) {
            float wf_pulse = 0.35 + 0.65 * (0.5 + 0.5 * sin(wf_time * 5.0));
            out_color = vec4(vec3(0.12, 1.0, 0.30) * wf_pulse + vec3(0.04, 0.16, 0.06), 1.0);
        } else if (wf_phys) {
            out_color = vec4(vec3(0.20, 0.78, 1.0), 1.0);
        } else {
            out_color = vec4(vec3(0.20, 0.44, 0.70), 1.0);
        }
        return;
    }

    vec3 cam_pos = scene.cam_pos_time.xyz;
    const float SEA_LEVEL = 64.0;
    vec3 v_world_pos = v_rel_pos + cam_pos;
    float horiz_d = length(v_rel_pos.xz);
#if !defined(ALLOW_DISCARD) || ALLOW_DISCARD == 1
    // Dalgalı Bayer 4x4 LOD Cross-Fade: kamera ilerledikçe küpler pat diye değil, tamamlayıcı dalga halinde yumuşakça dönüşür
    if (v_fade_raw != 0u) {
        float t_fade = float(v_fade_raw & 0xFFFFu) / 65535.0;
        bool is_fade_out = (v_fade_raw & 0x10000u) != 0u;
        // Çocuk ve ebeveynde birebir aynı parent_span (ebeveyn = 2x çocuk) -> sıfır delik, tam tamamlayıcı dalga
        float parent_span = max(v_voxel_m * (is_fade_out ? 32.0 : 64.0), 8.0);
        float wave_band = fract(horiz_d / (parent_span * 1.5));
        float t_wave = clamp(t_fade * 1.40 - wave_band * 0.40, 0.0, 1.0);
        float b_lod = bayer4x4_lod(ivec2(gl_FragCoord.xy));
        if (is_fade_out) {
            if (b_lod < t_wave) {
                discard;
            }
        } else {
            if (b_lod >= t_wave) {
                discard;
            }
        }
    }
#endif
    float time = scene.cam_pos_time.w;
    vec3 to_frag = v_rel_pos;
    float dist = length(to_frag);
    vec3 view_dir = -to_frag / max(dist, 0.001);
    vec3 sun_dir = normalize(scene.sun_dir_intensity.xyz);
    float sun_int = scene.sun_dir_intensity.w;
    vec3 n = normalize(v_normal);
#if defined(WATER_PASS) && WATER_PASS == 1
    const bool is_water = true;
#elif defined(WATER_PASS) && WATER_PASS == 0
    const bool is_water = false;
#else
    bool is_water = (v_flags & 1u) != 0u;
#endif
    bool in_mirror_cam = (scene.screen_hud_params.z < -0.5);
    bool is_underside = (!gl_FrontFacing && !is_water && !in_mirror_cam);
    if (is_underside) {
        n = -n;
    }
#if !defined(ALLOW_DISCARD) || ALLOW_DISCARD == 1
    if (in_mirror_cam) {
        vec3 mp_n = scene.mirror_plane.xyz;
        if (dot(mp_n, mp_n) >= 0.25 && dot(v_rel_pos, normalize(mp_n)) < scene.mirror_plane.w - 0.04) {
            discard;
        }
    }
#endif

    int dbg_view = int(round(scene.planet_seed_params.z));
    if (dbg_view >= 11 && dbg_view <= 14) {
        vec3 dbg_rgb = vec3(0.0);
        if (dbg_view == 11) {
            // 1. Pozisyon RGB (dünya koordinat gradyanı)
            dbg_rgb = fract(v_world_pos * 0.06);
        } else if (dbg_view == 12) {
            // 2. Yüzey Normali RGB (X=Kırmızı, Y=Yeşil, Z=Mavi)
            dbg_rgb = abs(n);
        } else if (dbg_view == 13) {
            // 3. Voksel İçi Yerel UV Izgarası (0..32 tam voksel birimi)
            vec3 f_uv = fract(v_tex_pos);
            vec2 uv2 = (abs(n.x) > 0.5) ? f_uv.zy : ((abs(n.y) > 0.5) ? f_uv.xz : f_uv.xy);
            dbg_rgb = vec3(uv2.x, uv2.y, 0.0);
        } else {
            // 4. Doğrusal Derinlik (Z-Buffer) Gri Tonlama
            float d_lin = 1.0 - clamp(dist / 120.0, 0.0, 1.0);
            dbg_rgb = vec3(d_lin);
        }
        out_color = vec4(dbg_rgb, 1.0);
        return;
    }
    bool is_emissive = (v_flags & 2u) != 0u;
#if !defined(ALLOW_DISCARD) || ALLOW_DISCARD == 1
    if (in_mirror_cam && is_emissive) {
        uint mat_chk = (v_flags >> 8u) & 0xFFu;
        if (mat_chk == 8u) {
            discard;
        }
    }
#endif
    bool is_foliage = (v_flags & 4u) != 0u;
    bool is_smooth = (v_flags & 8u) != 0u;
    bool is_dynamic_body = (v_flags & (1u << 19u)) != 0u;
    bool is_held_body = (v_flags & (1u << 20u)) != 0u;
    bool is_hovered_body = (v_flags & (1u << 21u)) != 0u;
    bool is_active_body = (v_flags & (1u << 22u)) != 0u;
    bool is_edited_chunk = (v_flags & (1u << 23u)) != 0u;

    // Düz tek renk modu: her malzeme temiz katı rengiyle (v_color) çizilir; desen tekrarı/harelenme yok.
    const vec3 RAW_NORMALS[6] = vec3[6](
        vec3( 1.0,  0.0,  0.0),
        vec3(-1.0,  0.0,  0.0),
        vec3( 0.0,  1.0,  0.0),
        vec3( 0.0, -1.0,  0.0),
        vec3( 0.0,  0.0,  1.0),
        vec3( 0.0,  0.0, -1.0)
    );
    uint face_id_raw = (v_flags >> 16u) & 7u;
    vec3 raw_n = RAW_NORMALS[min(face_id_raw, 5u)];

    // Dinamik fiziksel bloklarda doku koordinatı dünya pozisyonundan bağımsız sabit lokal uzayda tutulur
    // (taşıma ve sürtme sırasında üstteki voksellerin/dokunun kayması tamamen önlenir).
    vec3 tex_w = is_dynamic_body
        ? (v_tex_pos * v_voxel_m + vec3(
            float(v_chunk_hash & 0xFFu) * 0.37,
            float((v_chunk_hash >> 8u) & 0xFFu) * 0.29,
            float((v_chunk_hash >> 16u) & 0xFFu) * 0.41
        ))
        : v_world_pos;

    float detail_near = exp(-dist * 0.016);
    bool do_detail_noise = (!is_water && !is_emissive && detail_near > 0.015);

    float n_macro = 0.5;
    if (!is_water && !is_emissive) {
        n_macro = noise2(tex_w.xz * 0.18 + vec2(tex_w.y * 0.073, -tex_w.y * 0.059));
    }

    // Kesin mat_id tabanlı malzeme sınıflandırması (v_flags bit 8..15)
    uint mat_id = (v_flags >> 8u) & 0xFFu;
    bool is_grass_mat = (mat_id == 1u || mat_id == 11u || mat_id == 15u || mat_id == 16u || mat_id == 25u || mat_id == 26u || mat_id == 28u);
    bool is_dirt_mat = (mat_id == 2u || mat_id == 27u);
    bool is_snow_mat = (mat_id == 10u);
    bool is_ice_mat = (mat_id == 32u);
    bool is_sand_mat = (mat_id == 5u);
    bool is_black_sand = (mat_id == 17u || mat_id == 18u);
    bool is_wood_mat = (mat_id == 6u || mat_id == 19u || mat_id == 35u || (mat_id >= 45u && mat_id <= 49u));
    bool is_leaf_mat = is_foliage || (mat_id >= 37u && mat_id <= 44u) || (mat_id == 7u || mat_id == 12u || mat_id == 13u || mat_id == 14u || mat_id == 20u || mat_id == 21u || mat_id == 23u || mat_id == 30u || mat_id == 33u || mat_id == 36u);
    bool is_rock_mat = (mat_id == 3u || mat_id == 4u || mat_id == 22u || mat_id == 29u);
    bool is_foliage_surface = is_leaf_mat || is_grass_mat;
    float soft_mode = scene.foliage_params.x;
    float fol_soft = soft_mode * (is_foliage_surface ? 1.0 : 0.0);
    float fol_wrap_w = scene.foliage_params.y;
    float steep_cliff = 1.0 - smoothstep(0.18, 0.55, abs(n.y));

    vec3 tex_col = v_color;
    // Saf mikro-voksel sanat dili (Lay of the Land / Teardown tarzı):
    // Her 12.5 cm küp zaten bir piksel/texel gibi davrandığından gereksiz blok doku atlası ve
    // ekran-uzayı mikro-bump yerine tek bir hızlı voksel-bazlı ton kırılımı + makro arazi dalgası kullanılır.
    float v_rnd = 0.5;
    if (!is_water && !is_emissive) {
        ivec3 local_vc = ivec3(floor(v_tex_pos - raw_n * 0.25));
        ivec3 chunk_vc = ivec3(
            int(v_chunk_hash & 0x3FFu),
            int((v_chunk_hash >> 10u) & 0x3FFu),
            int((v_chunk_hash >> 20u) & 0x3FFu)
        );
        v_rnd = hash31(local_vc + chunk_vc * 37);
    }
    float bump_x = 0.0;
    float bump_z = 0.0;
    float rock_bump_y = 0.0;
    float rock_bump_h = 0.0;
    float sparkle = 0.0;
    float wet_spec = 0.0;
    float mat_spec = 0.0;
    float mat_rough = 0.72;
    float mat_f0 = 0.04;
    float mat_env_refl = 0.0;

    if (!is_water && !is_emissive) {
        if (is_black_sand) {
            float sea_wet = smoothstep(SEA_LEVEL + 3.2, SEA_LEVEL + 0.1, v_world_pos.y);
            float wetness = (mat_id == 18u) ? max(sea_wet, 0.72) : sea_wet;
            tex_col *= (0.94 + 0.12 * v_rnd);
            tex_col *= mix(1.0, 0.72, wetness);
            wet_spec = wetness * 0.58;
        } else if (is_sand_mat) {
            float wetness = is_dynamic_body ? 0.0 : smoothstep(SEA_LEVEL + 2.5, SEA_LEVEL + 0.1, v_world_pos.y);
            // Rüzgarlı çöl kumulu dalgaları + 12.5 cm kum tanesi kırılımı + dalga türevinden normal bükme
            float ripple_phase = tex_w.x * 0.55 + tex_w.z * 0.35 + n_macro * 4.0;
            float ripple = sin(ripple_phase) * 0.5 + 0.5;
            float ripple_d = cos(ripple_phase) * 0.085 * detail_near * smoothstep(0.45, 0.85, n.y);
            bump_x += ripple_d * 0.84;
            bump_z += ripple_d * 0.54;
            tex_col *= (0.92 + 0.10 * ripple + (v_rnd - 0.5) * 0.09);
            tex_col *= mix(1.0, 0.68, wetness);
            wet_spec = wetness * 0.42;
            if (do_detail_noise && wetness < 0.5) {
                float sand_glint = vnoise3(mod(tex_w, 64.0) * 28.0 + view_dir * 1.8);
                sparkle = max(sparkle, smoothstep(0.88, 0.97, sand_glint) * detail_near * (1.0 - wetness * 2.0) * 0.28);
            }
        } else if (is_snow_mat) {
            // Okunaklı Alp karı: güneşte patlamayan dengeli beyaz + rüzgar sürüklenme yamaları + belirgin voksel ton kırılımı
            vec2 sp = tex_w.xz;
            float drift_macro = noise2(sp * 0.032 + vec2(4.1, -7.3)) * 0.62
                              + noise2(sp * 0.11 - vec2(9.4, 3.2)) * 0.38;
            float drift_phase = sp.x * 0.28 + sp.y * 0.19 + n_macro * 3.8;
            float drift_wave = sin(drift_phase) * 0.5 + 0.5;
            float drift_d = cos(drift_phase) * 0.075 * detail_near * smoothstep(0.45, 0.88, n.y);
            bump_x += drift_d * 0.82;
            bump_z += drift_d * 0.56;

            // Temiz beyaz Alp karı: hafif serin gölgeli kırık beyaz vs saf taze kar (dama tahtası olmadan zarif ton farkı)
            vec3 snow_packed = tex_col * vec3(0.92, 0.94, 0.97);
            vec3 snow_fresh = tex_col * vec3(0.99, 0.995, 1.00);
            tex_col = mix(snow_packed, snow_fresh, smoothstep(0.22, 0.78, drift_macro * 0.72 + drift_wave * 0.28));

            // Her 6.25 cm kar bloğu arasında zarif, beyaza sadık mikro-ton ayrımı (dama tahtası olmadan)
            float s_hue = fract(v_rnd * 5.73);
            vec3 s_tint = mix(vec3(0.985, 0.992, 1.008), vec3(1.008, 1.004, 0.996), s_hue);
            tex_col *= (0.970 + 0.055 * v_rnd) * s_tint;
            mat_spec = 0.14;
            mat_rough = 0.50;
            mat_f0 = 0.025;
        } else if (is_ice_mat) {
            tex_col *= (0.95 + 0.10 * v_rnd);
            mat_spec = 0.90;
            mat_rough = 0.08;
            mat_f0 = 0.035;
            mat_env_refl = 0.48;
        } else if (is_grass_mat) {
            // Dokunsal orman tabanı: serin gölgeli yosun + sıcak çam iğnesi yamaları + doğal humus benekleri + güçlü küp kontrastı
            vec2 gp = tex_w.xz;
            float macro_g = noise2(gp * 0.048) * 0.62 + noise2(gp * 0.16) * 0.38;
            float soil_n = noise2(gp * 0.11 + vec2(17.3, -9.1)) * 0.58
                         + noise2(gp * 0.36 - vec2(4.7, 13.2)) * 0.42;
            // Yumuşak mod: düşük frekanslı, dünya-uzayında akışkan çayır ton dalgası
            float soft_g = noise2(gp * 1.9 + vec2(3.1, 8.7)) * 0.62
                         + noise2(gp * 4.6 - vec2(6.3, 2.9)) * 0.38;
            float soft_g_hue = noise2(gp * 1.25 + vec2(11.7, -4.2) + vec2(tex_w.y * 1.3));
            vec3 meadow_deep = tex_col * vec3(0.70, 0.78, 0.68);
            vec3 meadow_warm = tex_col * vec3(1.18, 1.02, 0.66);
            // Yumuşak modda makro yama kontrastı da hafifçe yumuşar (keskin halı deseni yerine sakin geçiş)
            meadow_deep = mix(meadow_deep, tex_col, 0.22 * fol_soft);
            meadow_warm = mix(meadow_warm, tex_col, 0.30 * fol_soft);
            tex_col = mix(meadow_deep, tex_col, smoothstep(0.24, 0.70, macro_g));
            tex_col = mix(tex_col, meadow_warm, smoothstep(0.60, 0.90, macro_g) * 0.48);
            // Orman tabanında doğal kahverengi çam iğnesi / nemli toprak yamaları (düz yeşil halı hissini kırar!)
            float dirt_jitter = mix(v_rnd, soft_g, fol_soft);
            float dirt_mask = smoothstep(0.65, 0.84, soil_n + (dirt_jitter - 0.5) * 0.12) * smoothstep(0.50, 0.85, n.y);
            vec3 forest_soil = mix(vec3(0.20, 0.15, 0.10), vec3(0.29, 0.21, 0.13), mix(v_rnd, soft_g, fol_soft));
            tex_col = mix(tex_col, forest_soil, dirt_mask * mix(0.52, 0.32, fol_soft));

            // Arazi basamak yumuşatma (Terrace Soil/Moss Blend): dik basamak yan yüzlerinde sert merdiven
            // çizgilerini kırmak için üstten sarkan yosun + alt kısımda nemli orman toprağı harmanlanır
            float side_step = 1.0 - smoothstep(0.18, 0.68, abs(n.y));
            if (side_step > 0.01) {
                float step_y_f = fract(v_tex_pos.y);
                float moss_hang = smoothstep(0.32, 0.82, step_y_f + (soil_n - 0.5) * 0.45);
                vec3 damp_soil = mix(vec3(0.16, 0.13, 0.09), vec3(0.24, 0.19, 0.13), soil_n);
                vec3 side_moss = tex_col * vec3(0.78, 0.86, 0.74);
                vec3 terrace_col = mix(damp_soil, side_moss, moss_hang * 0.68);
                tex_col = mix(tex_col, terrace_col, side_step * mix(0.78, 0.45, fol_soft));
            }

            // Güçlü, okunaklı 6.25 cm voksel küp ton & renk kırılımı (yan basamaklarda daha yumuşak).
            // Yumuşak mod: voksel-başı hash benekleri yerine komşu küpleri kaynaştıran düz ton.
            float v_hue = fract(v_rnd * 7.31);
            float v_smooth = mix(v_rnd, soft_g, fol_soft);
            float hue_smooth = mix(v_hue, soft_g_hue, fol_soft);
            vec3 vox_tint = mix(vec3(0.96, 0.99, 0.98), vec3(1.04, 1.01, 0.95), hue_smooth);
            vox_tint = mix(vec3(1.0), vox_tint, mix(1.0, 0.42, fol_soft));
            float var_amp = mix(mix(0.14, 0.07, side_step), 0.075, fol_soft);
            tex_col *= (1.0 - var_amp * 0.5 + var_amp * v_smooth) * vox_tint;
        } else if (is_dirt_mat) {
            float soil_g = noise2(tex_w.xz * 0.22 + vec2(5.2, -3.8)) * 0.65
                         + noise2(tex_w.xz * 0.75) * 0.35;
            tex_col *= (0.88 + 0.12 * soil_g + (v_rnd - 0.5) * 0.07);
        } else if (is_rock_mat) {
            // Temiz bloğumsu taş: voksel-başı keskin benek yerine yumuşak mottling + ince doku.
            float strata_warp = (n_macro - 0.5) * 1.9 + sin(tex_w.x * 0.042 + tex_w.z * 0.036) * 1.3;
            float strata_coord = tex_w.y * 0.44 + strata_warp;
            float strata_band = sin(strata_coord * 1.9) * 0.62 + sin(strata_coord * 4.7 + 1.3) * 0.38;
            vec2 cliff_uv = vec2(tex_w.x + tex_w.z * 0.82, tex_w.y);
            float grain_med = noise2(cliff_uv * 1.65 + vec2(3.7, -5.1)) - 0.5;
            float grain_fine = (noise2(cliff_uv * 5.8 + vec2(-11.3, 7.9)) - 0.5) * detail_near;
            float rock_patch = noise2(tex_w.xz * 0.65 + vec2(tex_w.y * 0.42, -tex_w.y * 0.37)) * 0.60
                             + noise2(tex_w.xz * 2.1 + vec2(-tex_w.y * 0.9, tex_w.y * 0.7)) * 0.40 - 0.5;
            float vox_w = is_smooth ? 0.0 : (1.0 - smoothstep(0.4, 1.5, v_voxel_m));
            float vox_fine = (v_rnd - 0.5) * 0.045 * vox_w;

            float rock_luma = dot(tex_col, vec3(0.299, 0.587, 0.114));
            float dark_rock_lift = (1.0 - smoothstep(0.16, 0.34, rock_luma)) * steep_cliff;
            tex_col = mix(tex_col, max(tex_col, vec3(0.24, 0.24, 0.25)), dark_rock_lift * 0.70);

            vec3 warm_mineral = tex_col * vec3(1.05, 1.01, 0.94);
            vec3 cool_mineral = tex_col * vec3(0.95, 0.97, 1.02);
            tex_col = mix(cool_mineral, warm_mineral, clamp(0.5 + strata_band * 0.30 + rock_patch * 0.26 + vox_fine * 0.5, 0.0, 1.0));
            float rock_var = steep_cliff * (strata_band * 0.055 + grain_med * 0.045 + grain_fine * 0.025 + rock_patch * 0.10 + vox_fine * 0.6)
                           + (1.0 - steep_cliff) * (grain_med * 0.035 + rock_patch * 0.07 + vox_fine * 0.6);
            tex_col *= (1.0 + rock_var);

            float strata_deriv = cos(strata_coord * 1.9) * 0.62 + cos(strata_coord * 4.7 + 1.3) * 0.38;
            float cliff_relief = steep_cliff * (0.35 + 0.65 * detail_near);
            rock_bump_y = (strata_deriv * 0.10 + grain_fine * 0.06) * cliff_relief;
            rock_bump_h = (grain_med * 0.08 + grain_fine * 0.07) * cliff_relief;
            mat_spec = 0.22 * detail_near;
            mat_rough = 0.62;
        } else if (is_wood_mat) {
            ivec3 vc = ivec3(floor(v_tex_pos - raw_n * 0.25));
            vec3 bark_cell = vec3(float(vc.x), floor(float(vc.y) * 0.35), float(vc.z));
            float h_grain = fract(sin(dot(bark_cell, vec3(127.1, 311.7, 74.7))) * 43758.5453) * 2.0 - 1.0;
            float bark_val = 1.0 + h_grain * 0.07;
            vec3 bark_hue = mix(vec3(0.97, 0.98, 1.01), vec3(1.03, 0.99, 0.94), h_grain * 0.5 + 0.5);
            tex_col = clamp(tex_col * bark_val * bark_hue, 0.01, 1.0);
        } else if (is_leaf_mat) {
            ivec3 vc = ivec3(floor(v_tex_pos - raw_n * 0.25));
            float h_val = fract(sin(dot(vec3(vc), vec3(12.9898, 78.233, 37.719))) * 43758.5453) * 2.0 - 1.0;
            float h_hue = fract(sin(dot(vec3(vc), vec3(93.989, 67.345, 41.231))) * 43758.5453);
            // Yumuşak mod: yaprak voksellerini keskin beneklerden arındır, akışkan ton dalgasına geçir.
            float soft_l = noise2(v_world_pos.xz * 3.1 + vec2(v_world_pos.y * 2.1, -v_world_pos.y * 1.6));
            float soft_lh = noise2(v_world_pos.xz * 1.3 + vec2(4.9, 6.2) + v_world_pos.y * 2.0);
            h_val = mix(h_val, (soft_l - 0.5) * 2.0, fol_soft);
            h_hue = mix(h_hue, soft_lh, fol_soft);
            vec3 leaf_shift = mix(vec3(0.88, 0.96, 1.04), vec3(1.12, 1.03, 0.84), h_hue);
            leaf_shift = mix(vec3(1.0), leaf_shift, mix(1.0, 0.45, fol_soft));
            tex_col = clamp(tex_col * (1.0 + h_val * mix(0.18, 0.035, fol_soft)) * leaf_shift, 0.01, 1.0);
        } else {
            tex_col *= (0.94 + 0.12 * v_rnd);
            mat_spec = 0.18 * detail_near;
            mat_rough = 0.65;
        }
        if (!is_snow_mat && !is_ice_mat && !is_dynamic_body) {
            // Dalgalı doğal ıslak kıyı kuşağı (SEA_LEVEL..SEA_LEVEL+1.15 m): su çizgisinde koyulaşmış ve parlak ıslak kaya/kum
            float wet_wave = (noise2(v_world_pos.xz * 0.55) - 0.5) * 0.32;
            float shore_wet = smoothstep(SEA_LEVEL + 1.15 + wet_wave, SEA_LEVEL + 0.04, v_world_pos.y);
            float wet_darken = is_sand_mat ? 0.54 : (is_rock_mat ? 0.60 : 0.68);
            tex_col *= mix(1.0, wet_darken, shore_wet);
            wet_spec = max(wet_spec, shore_wet * (is_sand_mat ? 0.68 : (is_rock_mat ? 0.60 : 0.42)));
        }
    }

    // Yumuşak bitki/çimen modu (KeyJ): hafif desatürasyon, açık zeytin/sarı-yeşil ton,
    // düşük spec / yüksek roughness (plastik/boyalı blok parlaklığı yok).
    if (is_foliage_surface && scene.foliage_params.x > 0.5) {
        float fol_a = scene.foliage_params.x;
        float fol_lum = dot(tex_col, vec3(0.299, 0.587, 0.114));
        tex_col = mix(tex_col, tex_col * vec3(1.05, 1.025, 0.86) + vec3(0.025, 0.03, 0.012), 0.34 * fol_a);
        tex_col = mix(vec3(fol_lum), tex_col, 1.0 - scene.foliage_params.w * fol_a);
        mat_spec = mix(mat_spec, 0.015, fol_a);
        mat_rough = mix(mat_rough, 0.96, fol_a);
        mat_f0 = mix(mat_f0, 0.015, fol_a);
        mat_env_refl *= (1.0 - 0.92 * fol_a);
    }

    // Dinamik hava durumu: kar örtüsü ve yağmur ıslaklığı (su altı ve yüksek göl tabanı hariç)
    bool cam_in_water_pre = (scene.planet_seed_params.w < -0.5);
    bool in_high_lake_bed = cam_in_water_pre && (cam_pos.y > SEA_LEVEL + 0.5) && (v_world_pos.y < cam_pos.y + 8.0);
    if (!is_water && !is_emissive && v_world_pos.y > SEA_LEVEL + 0.12 && !in_high_lake_bed) {
        float open_sky = smoothstep(0.42, 0.72, v_ao);
        float dyn_snow = scene.weather_params.w;
        float snow_mask = 0.0;
        if (dyn_snow > 0.01 && n.y > 0.30) {
            float sn_n = noise2(v_world_pos.xz * 0.45 + vec2(v_world_pos.y * 0.18, -v_world_pos.y * 0.14)) * 0.6
                       + noise2(v_world_pos.xz * 1.9 + vec2(-v_world_pos.y * 0.75, v_world_pos.y * 0.62)) * 0.4;
            float slope_ok = smoothstep(0.30, 0.68, n.y);
            snow_mask = smoothstep(1.0 - dyn_snow * 1.15, 1.12 - dyn_snow * 0.85, sn_n) * slope_ok * open_sky;
            tex_col = mix(tex_col, vec3(0.91, 0.94, 0.99), snow_mask * 0.92);
            if (do_detail_noise) {
                vec3 dp_s = mod(v_world_pos, 64.0);
                float glint_s = vnoise3(dp_s * 30.0 + view_dir * 2.0);
                sparkle = max(sparkle, smoothstep(0.85, 0.96, glint_s) * detail_near * snow_mask * 0.85);
                float n_fine_s = vnoise3(dp_s * 8.5);
                float n_micro_s = vnoise3(dp_s * 24.0);
                bump_x = mix(bump_x, (n_fine_s - 0.5) * 0.08 * detail_near, snow_mask);
                bump_z = mix(bump_z, (n_micro_s - 0.5) * 0.08 * detail_near, snow_mask);
            }
        }
        float dyn_wet = scene.weather_params.z * (1.0 - snow_mask) * open_sky;
        if (dyn_wet > 0.01) {
            float puddle = smoothstep(0.45, 0.82, n.y) * smoothstep(0.42, 0.72, n_macro);
            float wet_mat_scale = (is_grass_mat || is_leaf_mat) ? 0.16 : ((is_dirt_mat || is_wood_mat) ? 0.34 : 0.85);
            float wet_luma = dot(tex_col, vec3(0.299, 0.587, 0.114));
            float wet_dark_guard = mix(0.30, 1.0, smoothstep(0.18, 0.44, wet_luma)) * mix(0.26, 1.0, smoothstep(0.15, 0.55, abs(n.y)));
            tex_col *= mix(1.0, 0.80, dyn_wet * (0.45 + 0.40 * puddle) * wet_dark_guard);
            wet_spec = max(wet_spec, dyn_wet * wet_mat_scale * (0.35 + 0.55 * puddle));
            bump_x = mix(bump_x, 0.0, puddle * dyn_wet * 0.75);
            bump_z = mix(bump_z, 0.0, puddle * dyn_wet * 0.75);
            float rain_i = scene.weather_params.x;
            if (rain_i > 0.05 && dist < 42.0 && puddle > 0.12) {
                float r_fade = (1.0 - smoothstep(16.0, 42.0, dist)) * puddle * rain_i;
                for (int ri = 0; ri < 2; ri++) {
                    float sc = (ri == 0) ? 2.1 : 3.4;
                    vec2 rpos = v_world_pos.xz * sc + vec2(float(ri) * 7.3, float(ri) * 11.9);
                    vec2 rc = floor(rpos);
                    vec2 rp = fract(rpos) - 0.5;
                    float rnd = fract(sin(dot(rc, vec2(12.9898, 78.233))) * 43758.5453);
                    float r_ph = fract(time * (1.55 + rnd * 0.65) + rnd * 6.28);
                    float r_d = length(rp);
                    float ring = sin((r_d - r_ph * 0.48) * 44.0) * exp(-abs(r_d - r_ph * 0.48) * 14.0) * (1.0 - r_ph);
                    vec2 r_dir = rp / max(r_d, 0.001);
                    bump_x += r_dir.x * ring * r_fade * 0.14;
                    bump_z += r_dir.y * ring * r_fade * 0.14;
                }
            }
        }
    }

    if (fol_soft > 0.001) {
        wet_spec *= mix(1.0, 0.22, fol_soft);
        sparkle *= mix(1.0, 0.35, fol_soft);
    }

    // Yüzey normaline eksen-hizalı teğet kabartma + alfa yükseklik mikro-bump (dikey kayalıklarda gerçek 3B derinlik!)
    vec3 n_base = n;
    if (!is_smooth && !is_water && (is_grass_mat || is_sand_mat || is_snow_mat || is_dirt_mat) && abs(n.y) < 0.5) {
        float step_blend = smoothstep(18.0, 90.0, dist);
        n_base = normalize(mix(n, vec3(0.0, 1.0, 0.0), step_blend * 0.22));
    }
    vec3 bump_vec = abs(n_base.y) > 0.5
        ? vec3(bump_x, 0.0, bump_z)
        : (abs(n_base.x) > 0.5 ? vec3(0.0, bump_x, bump_z) : vec3(bump_x, bump_z, 0.0));
    bump_vec.y += rock_bump_y;
    if (abs(n_base.x) > 0.5) {
        bump_vec.z += rock_bump_h;
    } else if (abs(n_base.z) > 0.5) {
        bump_vec.x += rock_bump_h;
    }
    vec3 n_lit = normalize(n_base + bump_vec);
    if (soft_mode > 0.001 && !is_water && !is_emissive) {
        // Yumuşak mod: her voksel hücresini yuvarlak köşeli bir bloğa çevir (köşe/kenar çizgileri erir).
        vec3 cell_f = fract(v_tex_pos);
        vec3 off_l = voxel_round_offset(raw_n, cell_f, 0.46);
        vec3 axis_y = cross(v_local_axis_z, v_local_axis_x);
        vec3 off_w = v_local_axis_x * off_l.x + axis_y * off_l.y + v_local_axis_z * off_l.z;
        float round_w = soft_mode * 0.90 * exp(-dist * 0.030);
        n_lit = normalize(n_lit + off_w * round_w);
    }
    if (fol_soft > 0.001) {
        // Dik voksel yüzlerindeki sert yön değişimini yumuşak yaprak normaline doğru yuvarla.
        vec3 fol_soft_n = normalize(mix(n_lit, normalize(vec3(n_lit.x * 0.35, abs(n_lit.y) + 0.75, n_lit.z * 0.35)), 0.50 * fol_soft));
        n_lit = fol_soft_n;
    }

    vec3 albedo_srgb = clamp(tex_col, 0.0, 1.0);
    if (dbg_view == 2 && !is_water) {
        // RASTGELE BLOK + YÜZEY RENGİ MODU (`C` tuşu):
        // Chunk-yerel 0..32 tam voksel koordinatı + eğriliksiz raw_n + chunk_hash -> 2.5M m uzakta bile sıfır kayma/testere!
        ivec3 local_cell = ivec3(floor(v_tex_pos - raw_n * 0.25));
        ivec3 chunk_off = ivec3(
            int(v_chunk_hash & 0x3FFu),
            int((v_chunk_hash >> 10u) & 0x3FFu),
            int((v_chunk_hash >> 20u) & 0x3FFu)
        );
        ivec3 vox_cell = local_cell + chunk_off * 37;
        int f_i = int(min(face_id_raw, 5u));
        ivec3 f_off = ivec3(f_i * 73, f_i * 151, f_i * 283);
        float rr = hash31(vox_cell + f_off + ivec3(11, 29, 47)) * 0.5 + 0.5;
        float rg = hash31(vox_cell + f_off + ivec3(83, 13, 197)) * 0.5 + 0.5;
        float rb = hash31(vox_cell + f_off + ivec3(167, 211, 31)) * 0.5 + 0.5;
        albedo_srgb = vec3(0.14 + 0.80 * rr, 0.14 + 0.80 * rg, 0.14 + 0.80 * rb);
    } else if (dbg_view == 1) {
        // VOKSEL + LOD + AKTİF YÜKLENME DEBUG MODU (`V` tuşu):
        // Her LOD kademesi farklı renkte, her voksel küpü ince kenarlıklı, yeni yüklenenler ise PARLAK PEMBE!
        vec3 lod_col;
        if (v_voxel_m < 0.18) {
            lod_col = vec3(0.16, 0.90, 0.42); // LOD 0 (12.5 cm): Parlak Zümrüt Yeşili
        } else if (v_voxel_m < 0.36) {
            lod_col = vec3(0.12, 0.86, 0.96); // LOD 1 (25 cm): Camgöbeği
        } else if (v_voxel_m < 0.75) {
            lod_col = vec3(0.98, 0.88, 0.16); // LOD 2 (50 cm): Parlak Sarı
        } else if (v_voxel_m < 1.5) {
            lod_col = vec3(0.98, 0.52, 0.12); // LOD 3 (1 m): Turuncu
        } else if (v_voxel_m < 3.0) {
            lod_col = vec3(0.94, 0.24, 0.24); // LOD 4 (2 m): Kırmızı
        } else if (v_voxel_m < 6.0) {
            lod_col = vec3(0.68, 0.26, 0.96); // LOD 5 (4 m): Mor
        } else if (v_voxel_m < 12.0) {
            lod_col = vec3(0.24, 0.44, 0.98); // LOD 6 (8 m): Çivit Mavisi
        } else {
            lod_col = vec3(0.45, 0.52, 0.66); // LOD 7..9 (16..64 m): Gri-Mavi
        }
        // LOD rengi (flaşsız, temiz görünüm)
        // Her voksel hücresini net görebilmek için hafif voksel-içi ton + ince kenar çizgisi
        ivec3 dbg_cell = ivec3(floor(v_tex_pos - raw_n * 0.25));
        float dbg_rnd = hash31(dbg_cell);
        vec3 frac_d = fract(v_tex_pos);
        vec3 ed = min(frac_d, 1.0 - frac_d);
        float min_ed = abs(raw_n.y) > 0.5 ? min(ed.x, ed.z) : (abs(raw_n.x) > 0.5 ? min(ed.y, ed.z) : min(ed.x, ed.y));
        float grid_line = mix(0.62, 1.0, smoothstep(0.0, 0.08, min_ed));
        // Ağaç, çiçek ve taş voksellerini ayırt etmek için malzeme dokunuşu koru
        float mat_mix = is_foliage ? 0.30 : 0.14;
        albedo_srgb = clamp(mix(lod_col, tex_col, mat_mix) * (0.92 + 0.16 * dbg_rnd) * grid_line, 0.0, 1.0);
    }
    vec3 albedo = pow(albedo_srgb, vec3(2.15));

    bool is_day = (sun_dir.y >= 0.0);
    vec3 light_dir = is_day ? sun_dir : -sun_dir;
    float day_t = smoothstep(-0.08, 0.22, sun_dir.y);
    float sunset_t = smoothstep(-0.14, 0.08, sun_dir.y) * (1.0 - smoothstep(0.14, 0.42, sun_dir.y));

    float ndotl_raw = dot(n_lit, light_dir);
    float ndotl = max(ndotl_raw, 0.0);
    if (fol_soft > 0.001) {
        float wrapped = max((ndotl_raw + fol_wrap_w) / (1.0 + fol_wrap_w), 0.0);
        ndotl = mix(ndotl, wrapped, fol_soft);
    }
    float geom_ndotl = dot(n, light_dir);
    float csm_gate_lo = mix(0.0, -0.35, fol_soft);
    float csm_gate_hi = mix(0.07, 0.28, fol_soft);
    float csm_ndl = mix(ndotl, max(geom_ndotl, 0.0), fol_soft * 0.4);
    // Gercek 2-kademeli donanim golge haritasi (is_emissive icin bosuna CSM + bulut golgesi calismaz!)
    float csm_shadow = (!is_emissive && (is_water || geom_ndotl > csm_gate_lo))
        ? compute_csm_shadow(v_rel_pos, n, light_dir, csm_ndl, dist, is_water)
            * (is_water ? 1.0 : smoothstep(csm_gate_lo, csm_gate_hi, geom_ndotl))
        : (is_emissive ? 1.0 : 0.0);
    float cloud_shadow = (!is_emissive && scene.shadow_params.z > 0.5 && (ndotl > 0.001 || is_water))
        ? compute_cloud_shadow(v_world_pos, light_dir, time)
        : 1.0;
    float cloud_vis = mix(0.32, 1.0, cloud_shadow);
    float shadow = is_underside ? 0.0 : (csm_shadow * cloud_vis);

    // Gunduz sicak altin gunes, gece gercekci karanlik gumus-mavi ay isigi (Purkinje etkisi!)
    vec3 sun_col = mix(vec3(1.00, 0.91, 0.74), vec3(1.00, 0.62, 0.30), sunset_t);
    vec3 moon_col = vec3(0.30, 0.46, 0.84);
    vec3 light_col = is_day ? sun_col : moon_col;
    float active_int = is_day
        ? sun_int * 1.14 * smoothstep(0.0, 0.14, sun_dir.y)
        : 0.135 * smoothstep(0.0, 0.18, -sun_dir.y);

    // Per-vertex Voxel AO temas gölgeleri + yakın mesafe 12.5 cm mikro-voksel kenar pahı
    float overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);
    float ao_floor = mix(0.32, mix(0.42, 0.54, overcast), steep_cliff);
    float ao_pow = mix(1.32, mix(1.12, 0.96, overcast), steep_cliff);
    if (soft_mode > 0.001) {
        // Tüm voksellerde köşe diplerini yumuşat (sert karanlık kenar çizgisi yok)
        ao_floor = mix(ao_floor, 0.54, soft_mode);
        ao_pow = mix(ao_pow, 0.94, soft_mode);
    }
    if (fol_soft > 0.001) {
        // Yaprak/çimen dipleri gölgede sert kahve/siyaha düşmesin: yumuşak AO tabanı
        ao_floor = mix(ao_floor, 0.68, fol_soft);
        ao_pow = mix(ao_pow, 0.86, fol_soft);
    }
    float ao_lin = pow(clamp(v_ao, ao_floor, 1.0), ao_pow);
    float bevel_fade = (1.0 - smoothstep(10.0, 26.0, dist)) * (1.0 - smoothstep(0.18, 0.40, v_voxel_m))
        * mix(1.0, 0.15, fol_soft);
    float bevel_edge = 0.0;
    if (bevel_fade > 0.01 && !is_water && !is_emissive) {
        vec3 fv = fract(v_tex_pos);
        vec3 ed = min(fv, 1.0 - fv);
        float min_e = abs(raw_n.y) > 0.5 ? min(ed.x, ed.z) : (abs(raw_n.x) > 0.5 ? min(ed.y, ed.z) : min(ed.x, ed.y));
        // İnce kenar pahı: üst/güneş gören kenarda hafif sıcak parıltı, gölgede ince mikro-derz derinliği
        bevel_edge = (1.0 - smoothstep(0.0, 0.13, min_e)) * bevel_fade;
        ao_lin *= mix(1.0, 0.82, bevel_edge * (1.0 - shadow * 0.55));
    }

    // 3B Voksel Işık Hacmi (Mini Lumen GI): yalnızca 46 m içi yakın piksellerde çalışır (uzak dağ/ağaçta 0 texel read!)
    vec3 gi_bounce = vec3(0.0);
    float gi_sky_vis = 1.0;
    if (dist < 46.0 && scene.gi_origin_cell.w > 0.01) {
        vec3 gi_ext = vec3(64.0, 48.0, 64.0) * scene.gi_origin_cell.w;
        float gi_view_w = 0.55 * smoothstep(0.0, 0.25, dot(view_dir, n));
        vec3 gi_bias_dir = normalize(n + view_dir * gi_view_w);
        vec3 gi_sample_pos = v_world_pos + gi_bias_dir * (scene.gi_origin_cell.w * 0.58);
        vec3 gi_uvw = (gi_sample_pos - scene.gi_origin_cell.xyz) / gi_ext;
        vec3 edge_d = min(gi_uvw, 1.0 - gi_uvw);
        float gi_blend = smoothstep(0.0, 0.08, min(edge_d.x, min(edge_d.y, edge_d.z)));
        if (gi_blend > 0.001) {
            vec4 gi_val = texture(gi_volume_tex, clamp(gi_uvw, 0.005, 0.995));
            gi_sky_vis = mix(1.0, clamp(gi_val.a, 0.0, 1.0), gi_blend);
            gi_bounce = (gi_val.rgb * 4.0) * gi_blend;
        }
    }
    // Yalnızca gerçek yeraltı mağara derinliği için yumuşak yedek karartma (hacim dışındaki uzak duvarlar)
    float cave_dark = smoothstep(6.0, 26.0, scene.planet_seed_params.w);

    vec3 lit = vec3(0.0);
    if (!is_water && !is_emissive) {
        float hemi = n_lit.y * 0.5 + 0.5;
        // Soğuk, dengeli Kuzey/Alp ortam ışığı: yönlü güneşle belirgin ışık-gölge kontrastı (gölgeler serin mavi-gümüş, asla düz değil)
        vec3 sky_day = mix(vec3(0.30, 0.48, 0.78), vec3(0.46, 0.42, 0.54), sunset_t * 0.50);
        vec3 ground_day = mix(vec3(0.15, 0.20, 0.24), vec3(0.21, 0.19, 0.22), sunset_t * 0.40) * 0.96;
        vec3 sky_amb = mix(vec3(0.018, 0.032, 0.072), sky_day, day_t);
        vec3 ground_amb = mix(vec3(0.008, 0.012, 0.024), ground_day, day_t);
        vec3 overcast_sky_amb = mix(vec3(0.020, 0.030, 0.054), vec3(0.36, 0.42, 0.50), day_t);
        vec3 overcast_ground_amb = mix(vec3(0.010, 0.014, 0.024), vec3(0.20, 0.23, 0.26), day_t);
        sky_amb = mix(sky_amb, overcast_sky_amb, overcast * 0.48);
        ground_amb = mix(ground_amb, overcast_ground_amb, overcast * 0.48);
        vec3 ambient = mix(ground_amb, sky_amb, hemi) * mix(0.48, mix(0.52, 0.74, overcast), day_t);
        float bounce = max(dot(n_lit, normalize(vec3(-light_dir.x, 0.32, -light_dir.z))), 0.0);
        vec3 cool_bounce_col = is_day ? mix(light_col, vec3(0.76, 0.88, 1.04), 0.45) : light_col;
        ambient += cool_bounce_col * bounce * (is_day ? mix(0.11, 0.06, overcast) : 0.028);
        if (!is_underside) {
            float sky_vis_amb = smoothstep(0.25, 0.72, v_ao);
            vec3 vert_sky_col = mix(
                vec3(0.012, 0.018, 0.036),
                mix(vec3(0.28, 0.31, 0.36), vec3(0.35, 0.37, 0.40), overcast),
                day_t
            );
            float rock_boost = is_rock_mat ? 1.15 : 1.0;
            float vert_bounce_str = mix(0.26, 0.66, overcast) * mix(0.52, 1.0, sky_vis_amb) * rock_boost * gi_sky_vis * (1.0 - cave_dark * 0.85);
            ambient += vert_sky_col * steep_cliff * vert_bounce_str;
        }
        // Bulut altındaki ortam ışığını sert soğutmadan yumuşakça kısarak doğal bulut gölgesi ver
        vec3 cloud_shadow_tint = mix(vec3(0.92, 0.95, 1.04), vec3(1.0), cloud_shadow);
        ambient *= mix(0.84, 1.0, cloud_shadow) * mix(vec3(1.0), cloud_shadow_tint, day_t);
        // Gerçek 3B Voksel GI gökyüzü oklüzyonu + dolaylı sekme ışığı (pencereden odaya yumuşak akış!)
        float gi_corner_ao = smoothstep(0.38, 0.85, ao_lin);
        float local_sky = gi_sky_vis * mix(0.10, 1.0, gi_corner_ao) * mix(1.0, 0.12, cave_dark);
        ambient *= mix(0.018, 1.0, local_sky);
        ambient += gi_bounce * (0.04 + 0.96 * gi_corner_ao) * (0.35 + 0.65 * ao_lin);
        if (fol_soft > 0.001) {
            // Ground bounce + yükseltilmiş ortam tabanı: gölgedeki çimen/yaprak diplerini canlı tutar.
            vec3 fol_bounce = mix(vec3(0.10, 0.12, 0.07), vec3(0.17, 0.20, 0.10), day_t);
            float fol_up = clamp(n_lit.y * 0.5 + 0.65, 0.35, 1.0);
            ambient += (fol_bounce * (0.55 + 0.45 * overcast) + gi_bounce * 0.25)
                * fol_soft * fol_up * mix(0.35, 1.0, local_sky);
            ambient += sky_amb * (0.10 * fol_soft * fol_up);
        }

        // Gece insan gozunun renk algisi (Purkinje): canli yesil/kirmizi gece serin mavi-griye doner
        float luma = dot(albedo, vec3(0.2126, 0.7152, 0.0722));
        vec3 night_albedo = mix(albedo, vec3(luma) * vec3(0.74, 0.86, 1.15), 0.62);
        vec3 eff_albedo = mix(night_albedo, albedo, day_t);
        if (is_underside) {
            eff_albedo = vec3(0.06, 0.055, 0.05);
        }

        // Yaprak/cimen icin renk-uyumlu isik gecirgenligi (thin-foliage SSS - gunes ve ay isigi arkadan vurunca!)
        float sss_exp = mix(2.8, 1.85, fol_soft);
        float sss_view = pow(max(dot(-view_dir, light_dir), 0.0), sss_exp);
        vec3 sss_tint_soft = mix(vec3(0.62, 0.78, 0.30), eff_albedo * 1.25, 0.55);
        vec3 sss_tint = mix(mix(vec3(0.36, 0.98, 0.26), eff_albedo * 1.45, 0.65), sss_tint_soft, fol_soft);
        float sss_height = mix(0.72, 1.0, smoothstep(0.22, 0.85, n_lit.y * 0.5 + 0.5));
        vec3 sss_glow = is_leaf_mat
            ? sss_tint * sss_view * sss_height * (is_day ? mix(0.52, 0.42, fol_soft) : 0.28) * max(shadow, 0.20)
            : vec3(0.0);
        sss_glow *= mix(1.0, 0.82 + 0.55 * scene.foliage_params.z, fol_soft);

        vec3 direct = light_col * active_int * (vec3(ndotl * shadow) + sss_glow);
        float lightning = scene.wind_params.w * smoothstep(0.35, 0.75, v_ao);
        vec3 snow_amb = ambient;
        if (is_snow_mat && !is_underside) {
            // Temiz beyaz Alp karı: gölgede kirli griye çökmeden hafif ferah gökyüzü dolgusu
            vec3 snow_sky_fill = mix(vec3(0.018, 0.030, 0.060), vec3(0.32, 0.36, 0.42), day_t);
            float shadow_mask = 1.0 - clamp(ndotl * shadow, 0.0, 1.0);
            snow_amb = mix(ambient, ambient * vec3(0.98, 0.99, 1.03) + snow_sky_fill * 0.12, shadow_mask * 0.48);
        }
        lit = eff_albedo * (snow_amb * ao_lin + direct * mix(0.64, 1.0, ao_lin) + vec3(0.55, 0.72, 1.0) * lightning * (0.35 + 0.65 * max(n_lit.y, 0.15)));
        if (bevel_edge > 0.005) {
            lit += eff_albedo * light_col * (bevel_edge * shadow * active_int * mix(0.14, 0.06, fol_soft) * max(n_lit.y, 0.25));
        }
        lit += light_col * sparkle * shadow * active_int * 0.40;
        if (is_snow_mat && !is_underside) {
            // Kadifemsi ince kenar ışıltısı (velvet sheen)
            float ndv_s = max(dot(n_lit, view_dir), 0.0);
            float snow_rim = pow(1.0 - ndv_s, 3.2) * smoothstep(0.20, 0.85, n_lit.y) * ao_lin;
            vec3 rim_tint = mix(vec3(0.55, 0.76, 1.02), light_col * vec3(1.02, 1.05, 1.10), shadow * 0.65);
            lit += rim_tint * snow_rim * mix(0.035, 0.14, day_t) * (1.0 - overcast * 0.45);
        }
        if (mat_spec > 0.001) {
            float m_sp = ggx_spec(n_lit, view_dir, light_dir, mat_rough, mat_f0) * mat_spec * active_int * shadow * ndotl;
            lit += light_col * m_sp * 0.55;
        }
        if (mat_env_refl > 0.001) {
            float ndv_m = max(dot(n_lit, view_dir), 0.0);
            float f_env = mat_f0 + (1.0 - mat_f0) * pow(1.0 - ndv_m, 5.0);
            vec3 env_sky = sky_gradient(reflect(-view_dir, n_lit), light_dir);
            lit = mix(lit, env_sky * mix(0.35, 0.95, day_t), clamp(f_env * mat_env_refl * (1.0 - overcast * 0.35), 0.0, 0.62));
        }
        if (wet_spec > 0.001) {
            float w_rough = mix(0.28, 0.09, clamp(wet_spec, 0.0, 1.0));
            float w_sp = ggx_spec(n_lit, view_dir, light_dir, w_rough, 0.04) * wet_spec * active_int * shadow * ndotl;
            float w_fr = pow(1.0 - max(dot(n_lit, view_dir), 0.0), 4.0) * wet_spec * 0.14 * (1.0 - overcast * 0.35);
            lit += light_col * w_sp * 0.65 + sky_gradient(reflect(-view_dir, n_lit), light_dir) * w_fr * mix(0.12, 0.72, day_t);
        }
    }

    bool cam_in_water = (scene.planet_seed_params.w < -0.5);
    float sub_t = cam_in_water
        ? ((cam_pos.y <= SEA_LEVEL + 0.5) ? smoothstep(SEA_LEVEL + 0.25, SEA_LEVEL - 0.65, cam_pos.y) : 1.0)
        : 0.0;

    float out_alpha = 1.0;
    if (mat_id == 34u) {
        // Kozmik / Prizmatik Kırılma Camı: bloğun arkasındaki gerçek sahneyi (scene_color_tex) kromatik olarak kırar
        float fres_p = pow(1.0 - max(dot(n, view_dir), 0.0), 2.0);
        vec3 cell_p = floor(v_world_pos * 16.0);
        float h_p = fract(sin(dot(cell_p, vec3(12.9898, 78.233, 37.719))) * 43758.5453);
        vec3 bg_prism = vec3(0.10, 0.25, 0.55);
#if defined(WATER_PASS) && WATER_PASS == 1
        vec2 scr_uv = clamp(gl_FragCoord.xy / max(vec2(textureSize(depth_tex, 0)), vec2(1.0)), vec2(0.002), vec2(0.998));
        vec2 jit = vec2(h_p - 0.5, fract(h_p * 7.3) - 0.5) * 0.008;
        vec2 refract_off = n.xy * 0.032 + vec2(n.z, -n.x) * 0.018 + jit;
        vec3 bg_r = texture(scene_color_tex, clamp(scr_uv + refract_off * 1.45, vec2(0.002), vec2(0.998))).rgb;
        vec3 bg_g = texture(scene_color_tex, clamp(scr_uv + refract_off * 1.00, vec2(0.002), vec2(0.998))).rgb;
        vec3 bg_b = texture(scene_color_tex, clamp(scr_uv + refract_off * 0.55, vec2(0.002), vec2(0.998))).rgb;
        bg_prism = vec3(bg_r.r, bg_g.g, bg_b.b);
#endif
        float lum_p = dot(bg_prism, vec3(0.299, 0.587, 0.114));
        vec3 deep_indigo = vec3(0.025, 0.012, 0.24);
        vec3 cyan_ice    = vec3(0.24, 0.86, 1.05);
        vec3 prism_col = mix(deep_indigo, cyan_ice, smoothstep(0.08, 0.36, lum_p));
        prism_col += vec3(1.15, 0.45, 0.18) * clamp(bg_prism.r - bg_prism.b, 0.0, 1.0) * 1.8;
        prism_col = mix(prism_col, vec3(2.2, 2.35, 2.6), smoothstep(0.45, 0.82, lum_p) + fres_p * 0.40);
        lit = prism_col;
        out_alpha = 1.0;
    } else if (is_emissive) {
        // Sıcak Lumen Işık Küresi (CAMPFIRE_EMBER=24) vs soğuk buz çekirdeği (ICE_CORE=31) vs ayna/kristal (CRYSTAL=8)
        bool is_warm_light = (mat_id == 24u) || (mat_id != 8u && mat_id != 31u && v_color.r > v_color.b * 1.35);
        bool is_cold_ice = (mat_id == 31u);
        float fres_e = pow(1.0 - max(dot(n, view_dir), 0.0), 2.0);
        if (is_warm_light) {
            // Gerçek doygun ateş rengi (AgX tonemap'te beyaza patlamadan zengin turuncu-altın kor)
            float flick = 0.88 + 0.12 * sin(time * 13.7 + v_world_pos.x * 9.3 + v_world_pos.z * 7.1)
                + 0.06 * cos(time * 23.1 + v_world_pos.y * 14.0);
            float heat_n = fract(sin(dot(floor(v_world_pos * 16.0), vec3(12.9898, 78.233, 37.719))) * 43758.5453);
            float top_hot = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
            vec3 ember_dark = vec3(0.78, 0.14, 0.02);
            vec3 fire_orange = vec3(1.00, 0.42, 0.04);
            vec3 fire_yellow = vec3(1.00, 0.78, 0.14);
            vec3 core_col = mix(ember_dark, fire_orange, smoothstep(0.10, 0.70, top_hot + heat_n * 0.25));
            core_col = mix(core_col, fire_yellow, smoothstep(0.55, 1.0, top_hot + (1.0 - fres_e) * 0.30));
            lit = core_col * (1.38 + 0.36 * top_hot) * flick;
        } else if (is_cold_ice) {
            vec3 refl_dir = normalize(reflect(-view_dir, n));
            vec3 fallback_r = sky_gradient(refl_dir, light_dir) * mix(0.08, 1.0, gi_sky_vis) + gi_bounce * 0.65;
            float pulse_t = 0.95 + 0.05 * sin(time * 2.0 + v_world_pos.x * 1.1 + v_world_pos.z * 1.1);
            lit = mix(vec3(0.55, 0.86, 1.0), fallback_r, 0.45) * (0.85 + 0.35 * fres_e) * pulse_t;
        } else {
#ifdef SKIP_REFLECTION
            lit = v_color;
#else
            #include "mirror_ssr.glsl"
#endif
        }
    } else if (is_water) {
        #include "water_surface.glsl"
    } else {
        bool in_sea_under = (v_world_pos.y < SEA_LEVEL)
            && (cam_in_water || (scene.planet_seed_params.w < 0.5 && !is_underside));
        bool in_lake_under = cam_in_water
            && (cam_pos.y > SEA_LEVEL + 0.5)
            && (v_world_pos.y <= cam_pos.y + 10.0)
            && !is_underside;
        if (in_sea_under || in_lake_under) {
            // Su altındaki araziye canlı kromatik Voronoi kostik ağı + berrak Beer-Lambert renk soğurması
            float water_ref_y = (cam_pos.y > SEA_LEVEL + 0.5 && cam_in_water) ? (cam_pos.y + 1.5) : SEA_LEVEL;
            float depth_under = max(water_ref_y - v_world_pos.y, 0.15);
            float lake_fade = in_lake_under ? smoothstep(cam_pos.y + 10.0, cam_pos.y + 2.0, v_world_pos.y) : 1.0;
            float d_frac = clamp(depth_under / 40.0, 0.0, 1.0);
            float caust_dist_fade = 1.0 - smoothstep(75.0, 165.0, dist);
            if (caust_dist_fade > 0.005 && shadow > 0.01) {
                vec2 cp = v_world_pos.xz + light_dir.xz * (depth_under / max(light_dir.y, 0.24));
                vec2 c_pair = dual_voronoi_caustics(cp * 0.88, time);
                float sun_elev = smoothstep(0.05, 0.36, light_dir.y);
                float surf_face = smoothstep(-0.15, 0.38, n_lit.y) * (0.30 + 0.70 * max(dot(n_lit, light_dir), 0.0));
                float depth_att = smoothstep(0.0, 0.30, depth_under) * exp(-depth_under * 0.036);
                vec3 caustic_col = light_col * vec3(
                    c_pair.x * 1.04,
                    mix(c_pair.x, c_pair.y, 0.5) * 1.18,
                    c_pair.y * 1.12 + c_pair.x * 0.14
                );
                // Yüzeyden bakarken benekli leopar görünümü olmasın; su altında yumuşak doğal ışık kırılması
                float caust_str = cam_in_water ? 0.24 : 0.07;
                lit += caustic_col * shadow * active_int * sun_elev * surf_face * depth_att * caust_dist_fade * caust_str * lake_fade;
            }
            vec3 absorb = exp(-depth_under * vec3(0.036, 0.012, 0.011));
            lit *= mix(vec3(1.0), absorb, 0.56 * lake_fade);
            vec3 uw_tint = mix(vec3(0.004, 0.018, 0.030), vec3(0.014, 0.072, 0.105), day_t);
            lit = mix(lit, uw_tint, d_frac * 0.22 * lake_fade);
        }
    }

    // Kamera su altına girerken yumuşak geçiş (sığda kristal turkuaz, derinde zengin safir-teal su altı görüşü)
    if (sub_t > 0.001) {
        float cam_depth = clamp(max(-scene.planet_seed_params.w - 1.0, 0.0) / 34.0, 0.0, 1.0);
        vec3 shallow_fog = mix(vec3(0.005, 0.024, 0.036), vec3(0.028, 0.235, 0.240), day_t);
        vec3 deep_fog = mix(vec3(0.002, 0.010, 0.024), vec3(0.007, 0.075, 0.135), day_t);
        vec3 uw_col = mix(shallow_fog, deep_fog, cam_depth);
        float uw_sun = pow(max(dot(-view_dir, light_dir), 0.0), 3.2) * (is_day ? 1.0 : 0.18);
        uw_col += vec3(0.05, 0.28, 0.29) * uw_sun * (1.0 - cam_depth * 0.55) * 0.65;
        vec3 transmittance_uw = exp(-dist * vec3(0.024, 0.0075, 0.0085));
        vec3 uw_lit = lit * transmittance_uw + uw_col * (vec3(1.0) - transmittance_uw);
        lit = mix(lit, uw_lit, sub_t);
    }

    // Adaptive Atmospheric Fog + Sabah/Akşam Vadi Sisi & Rayleigh/Mie Güneş In-Scattering (HDR lineer uzay):
    // 1. Genel yükseklik sisi + sabah/akşam alçak vadilere (64..260 m) çöken nemli vadi sisi katmanı
    // 2. Gökyüzü (`sky_hud.frag`) ile %100 uyumlu Rayleigh + Mie saçılımı & sıcak güneş in-scattering
    // 3. Gölge-duyarlı güneş saçılımı + vadi tabanında toplanan yükseklik sisi (yüksek tepeler net kalır)
    float base_sigma = scene.fog_color_density.w;
    float fog_t = 0.0;
    float valley_optical = 0.0;
    float mid_haze_opt = 0.0;
    float valley_mist_opt = 0.0;
    float total_optical = 0.0;
    float hor_end = 24000.0;
    float low_alt_hor_mask = 0.0;
    float hor_fade = 0.0;
    float twilight_mist = smoothstep(-0.14, 0.06, sun_dir.y) * (1.0 - smoothstep(0.16, 0.48, sun_dir.y));
    if (base_sigma > 0.000005) {
        // 4-Katmanlı Sıcak Atmosferik Derinlik Sisi (flora.frag ile %100 senkron):
        // (1) Yakın-orta orman geçişi (> 40 m), (2) Orta-mesafe sıcak pus (> 35 m, yumuşak ramp),
        // (3) Alçak vadi & göl pusu (> 45 m), (4) Uzak dağ silüeti hava perspektifi (> 110 m)
        float fog_start = mix(40.0, 24.0, clamp((base_sigma - 0.0003) / 0.0012, 0.0, 1.0));
        float fog_dist = max(dist - fog_start, 0.0);

        const float H_FALLOFF = 0.0042;
        float cam_h = max(cam_pos.y - SEA_LEVEL, 0.0);
        float dy = v_world_pos.y - cam_pos.y;
        float b_dy = H_FALLOFF * dy;
        float height_integral = (abs(b_dy) > 0.001)
            ? (1.0 - exp(-b_dy)) / b_dy
            : 1.0 - 0.5 * b_dy;
        valley_optical = fog_dist * (base_sigma * 0.92) * exp(-H_FALLOFF * cam_h) * clamp(height_integral, 0.0, 2.4);

        float user_fog_scale = clamp(base_sigma / 0.00055, 0.0, 4.0);
        float strato_thin = exp(-max(cam_pos.y - 1400.0, 0.0) / 7500.0);

        // Katman 2: Orta-mesafe sıcak tozlu-altın atmosferik pus (ön planı bozmadan 35-55 m'den itibaren derinlik katmanları ayırır)
        if (dist > 35.0) {
            const float MID_H_FALLOFF = 0.0105;
            float mid_b_dy = MID_H_FALLOFF * dy;
            float mid_integral = (abs(mid_b_dy) > 0.001)
                ? (1.0 - exp(-mid_b_dy)) / mid_b_dy
                : 1.0 - 0.5 * mid_b_dy;
            float mid_ramp = smoothstep(35.0, 72.0, dist);
            float mid_sigma = 0.00115 * clamp(user_fog_scale, 0.45, 2.8)
                            * (1.0 + twilight_mist * 0.45 + overcast * 0.35);
            mid_haze_opt = (dist - 35.0) * mid_ramp * mid_sigma
                         * exp(-MID_H_FALLOFF * cam_h) * clamp(mid_integral, 0.0, 2.2) * strato_thin;
        }

        // Katman 3: Alçak vadi ve göl tabanlarına çöken, rüzgârla yavaşça akan canlı pus katmanı
        if (dist > 45.0) {
            float mist_boost = 1.25 + twilight_mist * 0.85 + scene.weather_params.x * 0.75 + scene.weather_params.y * 0.85;
            const float MIST_H_FALLOFF = 0.0240;
            float mist_b_dy = MIST_H_FALLOFF * dy;
            float mist_integral = (abs(mist_b_dy) > 0.001)
                ? (1.0 - exp(-mist_b_dy)) / mist_b_dy
                : 1.0 - 0.5 * mist_b_dy;
            vec2 mist_drift = vec2(time * 0.026, -time * 0.016);
            float mist_wisp = 0.62
                + 0.44 * noise2(v_world_pos.xz * 0.0075 + mist_drift)
                + 0.28 * noise2(v_world_pos.xz * 0.022 - mist_drift * 1.5);
            float ground_haze_sigma = 0.00042 * user_fog_scale * mist_boost * mist_wisp * exp(-max(cam_pos.y - SEA_LEVEL, 0.0) * 0.0038);
            valley_mist_opt = (dist - 45.0)
                * ground_haze_sigma
                * exp(-MIST_H_FALLOFF * cam_h) * clamp(mist_integral, 0.0, 1.85);
        }

        float aerial_optical = max(dist - 110.0, 0.0) * (base_sigma * 0.82) * strato_thin;
        total_optical = valley_optical + mid_haze_opt + valley_mist_opt + aerial_optical;
        float base_hor_end = 2.05 / max(base_sigma, 0.00010);
        float high_alt_hor = smoothstep(900.0, 2600.0, cam_pos.y);
        hor_end = mix(base_hor_end, max(base_hor_end, 24000.0), high_alt_hor);
        low_alt_hor_mask = 1.0 - smoothstep(3000.0, 9000.0, cam_pos.y);
        hor_fade = smoothstep(hor_end * 0.62, hor_end * 0.94, horiz_d) * low_alt_hor_mask;
        fog_t = max(min(1.0 - exp(-total_optical), 0.72), hor_fade);
    }

    // <95m yakın piksellerde fog_t <= 0.0005 iken pahalı Rayleigh/Mie sky_exact hesabını tamamen atla!
    vec3 fog_col = vec3(0.0);
    float eff_fog_t = clamp(fog_t * (1.0 - sub_t), 0.0, 1.0);
    if (eff_fog_t > 0.0005) {
        // common_atmo.glsl ortak Rayleigh + Mie gökyüzü (kod tekrarı kaldırıldı)
        vec3 rd_sky = -view_dir;
        float atmo_vis = 1.0;
        vec3 fog_lin = clamp(scene.fog_color_density.xyz, 0.0, 1.0);
        float sdot_sky_raw = dot(rd_sky, sun_dir);
        const vec3 tau_R = vec3(0.055, 0.130, 0.310);
        const float tau_M = 0.042;
        const float g_mie = 0.76;
        float air_sun = 1.0 / (max(sun_dir.y, 0.0) + 0.068);
        vec3 sun_trans = exp(-(tau_R + vec3(tau_M)) * air_sun);
        float hg_mie = (1.0 - g_mie * g_mie) / (4.0 * 3.14159265 * pow(max(1.0 + g_mie * g_mie - 2.0 * g_mie * sdot_sky_raw, 0.01), 1.5));
        float precip_overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);
        float twilight_fog = smoothstep(-0.22, -0.02, sun_dir.y) * (1.0 - smoothstep(-0.01, 0.12, sun_dir.y));
        vec3 sky_exact = compute_rayleigh_mie_sky(
            rd_sky,
            sun_dir,
            fog_lin,
            day_t,
            sunset_t,
            twilight_fog,
            atmo_vis,
            precip_overcast,
            scene.wind_params.w
        );

        float sun_lit_gate = clamp(shadow * smoothstep(-0.02, 0.28, ndotl), 0.0, 1.0);
        float air_scatter_gate = mix(0.42, 1.0, sun_lit_gate);
        float mie_forward = clamp(pow(max(dot(rd_sky, light_dir), 0.0), 3.0) * 0.62 + hg_mie * 0.22, 0.0, 1.0);
        float sun_scatter = mie_forward * air_scatter_gate;

        // Soğuk Kuzey / Alp gümüşi-mavi orta-mesafe pus + berrak buzul-mavi uzak dağ hava perspektifi
        vec3 alpine_far = mix(vec3(0.008, 0.016, 0.040), vec3(0.44, 0.58, 0.76), day_t);
        vec3 cool_haze_day = mix(vec3(0.54, 0.65, 0.78), vec3(0.78, 0.82, 0.90), (0.28 + 0.45 * twilight_mist) * smoothstep(-0.30, 0.85, sdot_sky_raw));
        vec3 cool_haze_col = mix(vec3(0.010, 0.018, 0.042), cool_haze_day, day_t);
        vec3 mist_sun_tint = mix(vec3(0.66, 0.76, 0.88), vec3(0.88, 0.86, 0.90), (0.32 + 0.52 * twilight_mist) * smoothstep(-0.25, 0.85, sdot_sky_raw));
        vec3 valley_mist_col = mix(vec3(0.010, 0.020, 0.046), mist_sun_tint, day_t);
        vec3 scatter_col = is_day
            ? mix(vec3(0.86, 0.92, 1.02), vec3(0.98, 0.66, 0.48), sunset_t) * mix(0.65, 1.12, clamp(sun_trans.r * 1.4, 0.0, 1.0))
            : vec3(0.14, 0.24, 0.48);
        float mid_ratio = clamp((mid_haze_opt + valley_optical * 0.5) / max(total_optical, 0.0001), 0.0, 1.0);
        float valley_ratio = clamp((valley_optical + valley_mist_opt) / max(total_optical, 0.0001), 0.0, 1.0);
        vec3 far_base = mix(fog_lin, alpine_far, 0.50);
        vec3 base_fog_col = mix(far_base, cool_haze_col, mid_ratio * 0.68);
        base_fog_col = mix(base_fog_col, valley_mist_col, valley_ratio * (0.44 + 0.26 * twilight_mist));
        if (precip_overcast > 0.01) {
            vec3 storm_fog_col = mix(vec3(0.022, 0.028, 0.042), vec3(0.28, 0.30, 0.34), day_t);
            base_fog_col = mix(base_fog_col, storm_fog_col, precip_overcast * 0.55);
        }
        if (scene.wind_params.w > 0.001) {
            base_fog_col += vec3(0.42, 0.58, 0.88) * scene.wind_params.w * 0.55 * atmo_vis;
        }
        fog_col = mix(
            base_fog_col,
            scatter_col,
            sun_scatter * (is_day ? 0.58 : 0.14) * (1.0 - precip_overcast * 0.45)
        );
        float far_sky_blend = smoothstep(hor_end * 0.38, hor_end * 0.90, horiz_d) * low_alt_hor_mask;
        fog_col = mix(fog_col, sky_exact, max(hor_fade, far_sky_blend));
    }

    // Dinamik nokta ışıklar (yerleştirilen ışık blokları, meşaleler, fenerler, kamp ateşleri)
    int pl_count = min(int(scene.point_light_meta.x + 0.5), 32);
    if (pl_count > 0 && !is_emissive) {
        vec3 pl_acc = vec3(0.0);
        vec3 pl_n = is_water ? n : n_lit;
        for (int li = 0; li < pl_count; ++li) {
            vec4 pr = scene.point_lights_pos_rad[li];
            vec3 to_l = pr.xyz - v_rel_pos;
            float d2 = dot(to_l, to_l);
            float rad = pr.w;
            if (d2 >= rad * rad) {
                continue;
            }
            float d = sqrt(max(d2, 1e-4));
            vec3 ldir = to_l / d;
            // 6-yönlü engel/duvar sızma engellemesi (etrafı kapatılan ışık dışarı sızmaz!)
            vec3 from_l = -ldir;
            vec3 dw = from_l * from_l;
            vec4 oa = scene.point_lights_occ_a[li];
            vec4 ob = scene.point_lights_occ_b[li];
            float max_d_dir = dw.x * ((from_l.x >= 0.0) ? oa.x : oa.w)
                            + dw.y * ((from_l.y >= 0.0) ? oa.y : ob.x)
                            + dw.z * ((from_l.z >= 0.0) ? oa.z : ob.y);
            float occ = 1.0 - smoothstep(max_d_dir - 0.10, max_d_dir + 0.35, d);
            if (occ <= 0.002) {
                continue;
            }
            float att_win = clamp(1.0 - d2 / (rad * rad), 0.0, 1.0);
            float att = ((att_win * att_win) / (1.0 + 0.14 * d2)) * occ;
            vec4 ci = scene.point_lights_col_int[li];
            float ndl = is_water
                ? 0.45
                : (fol_soft > 0.001
                    ? mix(max(dot(pl_n, ldir), 0.14), max((dot(pl_n, ldir) + fol_wrap_w) / (1.0 + fol_wrap_w), 0.10), fol_soft)
                    : max(dot(pl_n, ldir), 0.14));
            pl_acc += albedo * ci.rgb * (ci.w * att * ndl);
            if (is_water) {
                vec3 h_pl = normalize(ldir + view_dir);
                float sp_pl = pow(max(dot(n, h_pl), 0.0), 48.0);
                pl_acc += ci.rgb * (ci.w * att * sp_pl * 1.45);
            } else if (mat_spec > 0.05 || wet_spec > 0.05) {
                float pl_rough = (wet_spec > 0.05) ? mix(0.30, 0.12, clamp(wet_spec, 0.0, 1.0)) : mat_rough;
                float pl_sp = ggx_spec(pl_n, view_dir, ldir, pl_rough, mat_f0) * max(mat_spec, wet_spec);
                pl_acc += ci.rgb * (ci.w * att * pl_sp * 0.45);
            }
        }
        lit += pl_acc;
    }

    vec3 col = (eff_fog_t > 0.0005) ? mix(lit, fog_col, eff_fog_t) : lit;

#if WATER_PASS == 1
    // Açık denizde L3 kare sınırına gelmeden önce sky_hud.frag sonsuz okyanus formülüne %100 pürüzsüz erime -> 0 kare kenar!
    if (is_water && !cam_in_water && cam_pos.y > SEA_LEVEL + 0.02 && v_world_pos.y < SEA_LEVEL + 0.6) {
        vec3 rd_sea = -view_dir;
        if (rd_sea.y < -0.0004) {
            float seam_dist_t = smoothstep(380.0, 620.0, horiz_d);
            // Kıyı sığ sularını (vert_depth < 6m) koru, sadece derin açık denizde sonsuz okyanusa harmanla
            float raw_z_s = texture(depth_tex, clamp(gl_FragCoord.xy / max(scene.screen_hud_params.xy, vec2(1.0)), vec2(0.001), vec2(0.999))).r;
            float open_sea_m = 1.0;
            if (raw_z_s < 0.9999995) {
                vec2 suv = clamp(gl_FragCoord.xy / max(scene.screen_hud_params.xy, vec2(1.0)), vec2(0.001), vec2(0.999));
                vec4 ws = scene.inv_view_proj * vec4(suv * 2.0 - 1.0, raw_z_s, 1.0);
                vec3 srel = ws.xyz / max(abs(ws.w), 1e-5) * sign(ws.w);
                float vd = clamp(v_rel_pos.y - srel.y, 0.0, 36.0);
                open_sea_m = smoothstep(4.5, 13.0, vd);
            }
            float sea_seam_t = seam_dist_t * open_sea_m * smoothstep(64.6, 64.2, v_world_pos.y);
            if (sea_seam_t > 0.001) {
                float t_sea = (SEA_LEVEL - cam_pos.y) / rd_sea.y;
                vec2 hit_xz = cam_pos.xz + rd_sea.xz * t_sea;
                float sea_df = 1.0 / (1.0 + t_sea * 0.0014);
                vec2 w_dr = vec2(0.84, 0.54) * (time * 0.85);
                vec2 wp_s = hit_xz * 0.14 - w_dr;
                float n1 = noise2(wp_s * 0.42 + vec2(time * 0.12, -time * 0.08));
                float n2 = noise2(wp_s * 1.15 - vec2(time * 0.18, time * 0.14));
                vec3 wn_s = normalize(vec3(((n1 - 0.5) * 0.055 + (n2 - 0.5) * 0.030) * sea_df, 1.0, ((n2 - 0.5) * 0.055 - (n1 - 0.5) * 0.030) * sea_df));
                float ndv_s = max(dot(wn_s, view_dir), 0.001);
                float fr_s = 0.02 + 0.98 * pow(1.0 - ndv_s, 5.0);
                vec3 r_rd = reflect(rd_sea, wn_s);
                r_rd.y = max(r_rd.y, 0.01);

                // sky_hud.frag ile birebir aynı day_t / sunset_t / twilight_t / compute_rayleigh_mie_sky!
                float s_day_t = smoothstep(-0.10, 0.24, sun_dir.y);
                float s_sunset_t = smoothstep(-0.18, 0.08, sun_dir.y) * (1.0 - smoothstep(0.14, 0.45, sun_dir.y));
                float s_twilight_t = smoothstep(-0.22, -0.02, sun_dir.y) * (1.0 - smoothstep(0.02, 0.24, sun_dir.y));
                float s_atmo_vis = 1.0 - smoothstep(8000.0, 55000.0, cam_pos.y);
                vec3 fog_lin_s = clamp(scene.fog_color_density.xyz, 0.0, 1.0);
                float ov_s = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0) * s_atmo_vis;

                vec3 refl_sky = compute_rayleigh_mie_sky(
                    normalize(r_rd),
                    sun_dir,
                    fog_lin_s,
                    s_day_t,
                    s_sunset_t,
                    s_twilight_t,
                    s_atmo_vis,
                    ov_s,
                    scene.wind_params.w
                ) * mix(0.65, 0.96, s_day_t);

                vec3 hor_sky = compute_rayleigh_mie_sky(
                    normalize(vec3(rd_sea.x, 0.004, rd_sea.z)),
                    sun_dir,
                    fog_lin_s,
                    s_day_t,
                    s_sunset_t,
                    s_twilight_t,
                    s_atmo_vis,
                    ov_s,
                    scene.wind_params.w
                );

                vec3 mid_sea = mix(vec3(0.005, 0.036, 0.046), vec3(0.014, 0.42, 0.44), s_day_t);
                vec3 deep_sea = mix(vec3(0.002, 0.014, 0.032), vec3(0.005, 0.095, 0.195), s_day_t);
                float sh_mac = noise2(hit_xz * 0.008) * 0.65 + noise2(hit_xz * 0.025) * 0.35;
                vec3 sea_body = mix(deep_sea, mid_sea, clamp(0.21 + sh_mac * 0.14, 0.0, 1.0));
                vec3 inf_col = mix(sea_body, refl_sky, clamp(fr_s * 0.84, 0.0, 0.88));
                if (sun_dir.y > -0.04) {
                    vec3 hv_s = normalize(sun_dir + view_dir);
                    float ndh_s = max(dot(wn_s, hv_s), 0.0);
                    vec3 sun_cs = mix(vec3(1.0, 0.92, 0.78), vec3(1.0, 0.56, 0.28), s_sunset_t);
                    float sp_s = pow(ndh_s, 180.0) * 1.15 + pow(ndh_s, 28.0) * 0.16;
                    inf_col += sun_cs * sp_s * s_day_t * (1.0 - ov_s * 0.85);
                }
                float b_sig = max(scene.fog_color_density.w, 0.00018);
                float sf_t = 1.0 - exp(-max(t_sea - 95.0, 0.0) * b_sig * 0.82);
                float hb_s = smoothstep(-0.042, -0.001, rd_sea.y);
                inf_col = mix(inf_col, hor_sky, clamp(max(sf_t, hb_s * 0.92), 0.0, 1.0));
                col = mix(col, inf_col, sea_seam_t);
            }
        }
    }
#endif

    // Kırma (w=3.0..3.48 küp / w=4.0..4.48 küre) ve İnşa Modu (w=5.0 3B kutu / w=6.0 küre)
    // - Boşta bakarken (mine_prog == 0): kırılacak voksellerin şeffaf turuncu önizlemesi.
    // - Basılı tutarak kırarken (mine_prog > 0): turuncu iç dolgu kapanır, yalnız dış hat (outline)
    //   kalır ve kırılma yüzdesine (%0..%100) göre MC tarzı büyüyen piksel çatlak dokusu çizilir.
    if (!is_water && scene.brush_sphere.w > 2.75 && scene.brush_sphere.w < 6.25) {
        bool is_build_preview = (scene.brush_sphere.w > 4.5);
        bool is_destroy_preview = !is_build_preview;
        float preview_vis = 0.85;
        bool is_sphere_preview = (scene.brush_sphere.w > 3.5 && scene.brush_sphere.w < 4.5)
            || (scene.brush_sphere.w > 5.5);
        float base_w = is_sphere_preview ? 4.0 : 3.0;
        float mine_prog = is_destroy_preview
            ? clamp((scene.brush_sphere.w - base_w) / 0.46, 0.0, 1.0)
            : 0.0;
        bool is_mining_active = is_destroy_preview && (mine_prog > 0.005);

        float hx = max(scene.point_light_meta.y, 0.03125);
        float hy = (scene.point_light_meta.z > 0.01) ? scene.point_light_meta.z : hx;
        float hz = (scene.point_light_meta.w > 0.01) ? scene.point_light_meta.w : hx;
        vec3 half_ext = vec3(hx, hy, hz);
        float min_h = min(min(hx, hy), hz);
        float border_w = clamp(min_h * 0.075, 0.014, 0.065);
        vec3 outline_col = is_build_preview
            ? vec3(0.32, 0.96, 0.88)
            : (is_mining_active ? vec3(0.95, 0.96, 0.98) : vec3(1.0, 0.60, 0.22));

        bool inside_mine_area = false;
        if (is_sphere_preview) {
            // 6.25 cm voksel ızgarasına basamaklı voksel küre alanı
            vec3 cell_idx = floor(v_tex_pos - raw_n * 0.25);
            vec3 cell_center_rel = v_rel_pos + ((cell_idx + 0.5) - v_tex_pos) * v_voxel_m;
            float r_vox = length(cell_center_rel - scene.brush_sphere.xyz);
            float shell_w = max(v_voxel_m * 1.12, 0.075);
            bool in_sphere = is_destroy_preview
                ? (r_vox <= hx + 0.015)
                : (r_vox <= hx + 0.005 && r_vox >= max(hx - shell_w, 0.0));
            if (in_sphere) {
                inside_mine_area = is_mining_active;
                vec3 fv_hl = fract(v_tex_pos);
                vec3 ed_hl = min(fv_hl, 1.0 - fv_hl);
                float min_e = (abs(raw_n.y) > 0.5)
                    ? min(ed_hl.x, ed_hl.z)
                    : ((abs(raw_n.x) > 0.5) ? min(ed_hl.y, ed_hl.z) : min(ed_hl.x, ed_hl.y));
                float vox_rim = 1.0 - smoothstep(0.04, 0.14, min_e);
                if (is_mining_active) {
                    // Kırarken iç ortak çizgiler yok: yalnız gerçekten dışa (küre dışına) bakan kenarları çiz.
                    vec3 u_axis = (abs(raw_n.y) > 0.5) ? vec3(1.0, 0.0, 0.0) : ((abs(raw_n.x) > 0.5) ? vec3(0.0, 1.0, 0.0) : vec3(1.0, 0.0, 0.0));
                    vec3 v_axis = (abs(raw_n.y) > 0.5) ? vec3(0.0, 0.0, 1.0) : ((abs(raw_n.x) > 0.5) ? vec3(0.0, 0.0, 1.0) : vec3(0.0, 1.0, 0.0));
                    float fu = dot(fv_hl, u_axis);
                    float fv_c = dot(fv_hl, v_axis);
                    float r_thresh = hx + 0.015;
                    bool out_u0 = length((cell_center_rel - u_axis * v_voxel_m) - scene.brush_sphere.xyz) > r_thresh;
                    bool out_u1 = length((cell_center_rel + u_axis * v_voxel_m) - scene.brush_sphere.xyz) > r_thresh;
                    bool out_v0 = length((cell_center_rel - v_axis * v_voxel_m) - scene.brush_sphere.xyz) > r_thresh;
                    bool out_v1 = length((cell_center_rel + v_axis * v_voxel_m) - scene.brush_sphere.xyz) > r_thresh;
                    float outer_rim = 0.0;
                    if (out_u0) outer_rim = max(outer_rim, 1.0 - smoothstep(0.045, 0.14, fu));
                    if (out_u1) outer_rim = max(outer_rim, 1.0 - smoothstep(0.045, 0.14, 1.0 - fu));
                    if (out_v0) outer_rim = max(outer_rim, 1.0 - smoothstep(0.045, 0.14, fv_c));
                    if (out_v1) outer_rim = max(outer_rim, 1.0 - smoothstep(0.045, 0.14, 1.0 - fv_c));
                    if (outer_rim > 0.05) {
                        col = mix(col, outline_col, outer_rim * 0.85);
                    }
                } else {
                    float fill = is_destroy_preview ? 0.20 : 0.14;
                    col = mix(col, outline_col, (fill + vox_rim * 0.32) * preview_vis);
                }
            }
        } else {
            // 3B bağımsız X/Y/Z kutu (veya 2-nokta çekme duvarı) dış hat çerçevesi
            vec3 dv = abs(v_rel_pos - scene.brush_sphere.xyz);
            if (dv.x <= half_ext.x + 0.006 && dv.y <= half_ext.y + 0.006 && dv.z <= half_ext.z + 0.006) {
                inside_mine_area = is_mining_active;
                vec3 edge_d = half_ext - dv;
                float face_edge = (abs(raw_n.y) > 0.5)
                    ? min(edge_d.x, edge_d.z)
                    : ((abs(raw_n.x) > 0.5) ? min(edge_d.y, edge_d.z) : min(edge_d.x, edge_d.y));
                float outer_line = 1.0 - smoothstep(border_w * 0.45, border_w, face_edge);
                if (outer_line > 0.01) {
                    col = mix(col, outline_col, outer_line * (is_mining_active ? 0.78 : 0.92 * preview_vis));
                } else if (!is_mining_active && (is_destroy_preview || is_build_preview)) {
                    vec3 fv_hl = fract(v_tex_pos);
                    vec3 ed_hl = min(fv_hl, 1.0 - fv_hl);
                    float min_e = (abs(raw_n.y) > 0.5)
                        ? min(ed_hl.x, ed_hl.z)
                        : ((abs(raw_n.x) > 0.5) ? min(ed_hl.y, ed_hl.z) : min(ed_hl.x, ed_hl.y));
                    float vox_rim = 1.0 - smoothstep(0.04, 0.14, min_e);
                    col = mix(col, outline_col, (is_destroy_preview ? (0.16 + vox_rim * 0.32) : (0.10 + vox_rim * 0.24)) * preview_vis);
                }
            }
        }

        // MC / ağaç kesimi tarzı 8 aşamalı ilerleyen çatlak dokusu (yalnız aktif kırma alanında!)
        if (inside_mine_area) {
            float stage = clamp(floor(mine_prog * 8.0 + 0.35) / 8.0, 0.125, 1.0);
            // Yüzey düzleminde 4x alt-voksel piksel ızgarasına kilitli keskin çatlaklar
            vec2 face_uv = (abs(raw_n.y) > 0.5)
                ? v_tex_pos.xz
                : ((abs(raw_n.x) > 0.5) ? v_tex_pos.yz : v_tex_pos.xy);
            float crack_scale = clamp(0.45 / max(min_h, 0.03125), 0.75, 2.5);
            vec2 p_pix = floor(face_uv * 6.0 * crack_scale) / 6.0;
            vec2 cell_i = floor(p_pix);
            vec2 cell_f = fract(p_pix);
            // 3x3 Voronoi çatlak ağı (f2 - f1 küçükse damar çizgisi üzerindeyiz)
            float f1 = 8.0;
            float f2 = 8.0;
            for (int oy = -1; oy <= 1; ++oy) {
                for (int ox = -1; ox <= 1; ++ox) {
                    vec2 g = vec2(float(ox), float(oy));
                    vec2 id = cell_i + g;
                    vec2 rnd = fract(sin(vec2(dot(id, vec2(127.1, 311.7)), dot(id, vec2(269.5, 183.3)))) * 43758.5453);
                    vec2 r = g + rnd * 0.78 + 0.11 - cell_f;
                    float d = dot(r, r);
                    if (d < f1) {
                        f2 = f1;
                        f1 = d;
                    } else if (d < f2) {
                        f2 = d;
                    }
                }
            }
            float edge_dist = sqrt(f2) - sqrt(f1);
            // Merkezden dışa doğru büyüyen kırılma dalgası
            float radial = length(v_rel_pos - scene.brush_sphere.xyz) / max(length(half_ext), 0.04);
            float reach = smoothstep(stage * 1.18 + 0.12, max(stage * 1.18 - 0.32, 0.0), radial);
            float crack_w = mix(0.055, 0.24, stage);
            float primary_crack = (1.0 - smoothstep(crack_w * 0.35, crack_w, edge_dist)) * reach;
            // İkincil ince çatlak dalları (%45 sonrası belirginleşir)
            float fine_t = smoothstep(0.35, 0.95, stage);
            float fine_crack = (1.0 - smoothstep(0.03, 0.11, edge_dist * 1.65)) * fine_t * reach;
            float crack_mask = clamp(max(primary_crack, fine_crack * 0.72), 0.0, 1.0);
            // Kırılan parçanın genel hafif kararması + koyu çatlak yarığı
            float bruise = stage * 0.18 * reach;
            col *= (1.0 - bruise);
            col = mix(col, col * 0.12, crack_mask * (0.65 + 0.30 * stage));
        }
    }

    // Minecraft F3+G tarzı Ana Chunk (16 m × 16 m = 256 m², sarı) ve Alt-Chunk (4 m × 4 m, camgöbeği) sınır ızgarası (F10)
    if (!is_water && dbg_view == 3) {
        vec3 p4 = fract(v_world_pos * 0.25) * 4.0;
        vec3 e4 = min(p4, 4.0 - p4);
        vec3 p16 = fract(v_world_pos * 0.0625) * 16.0;
        vec3 e16 = min(p16, 16.0 - p16);
        float w4 = clamp(0.032 + dist * 0.0011, 0.032, 0.12);
        float w16 = clamp(0.060 + dist * 0.0016, 0.060, 0.30);

        float dx4 = (abs(raw_n.x) < 0.5) ? e4.x : 999.0;
        float dz4 = (abs(raw_n.z) < 0.5) ? e4.z : 999.0;
        float dx16 = (abs(raw_n.x) < 0.5) ? e16.x : 999.0;
        float dz16 = (abs(raw_n.z) < 0.5) ? e16.z : 999.0;
        float d4 = min(dx4, dz4);
        float d16 = min(dx16, dz16);

        float sub_line = (1.0 - smoothstep(w4 * 0.5, w4, d4)) * (1.0 - smoothstep(42.0, 110.0, dist));
        float main_line = (1.0 - smoothstep(w16 * 0.5, w16, d16)) * (1.0 - smoothstep(180.0, 520.0, dist));
        if (sub_line > 0.01) {
            col = mix(col, vec3(0.18, 0.85, 1.05), sub_line * 0.65);
        }
        if (main_line > 0.01) {
            col = mix(col, vec3(1.15, 0.96, 0.16), main_line * 0.92);
        }
    }

    // Düzenlenmiş (inşa/kazı/kayıttan yüklenmiş) LOD 0 chunk'ları: macenta 2 m çerçeve + hafif ton (F10)
    if (!is_water && dbg_view == 3 && is_edited_chunk) {
        col = mix(col, vec3(1.0, 0.30, 0.86), 0.10);
        vec3 p2 = fract(v_world_pos * 0.5) * 2.0;
        vec3 e2 = min(p2, 2.0 - p2);
        float dx2 = (abs(raw_n.x) < 0.5) ? e2.x : 999.0;
        float dy2 = (abs(raw_n.y) < 0.5) ? e2.y : 999.0;
        float dz2 = (abs(raw_n.z) < 0.5) ? e2.z : 999.0;
        float d2 = min(min(dx2, dy2), dz2);
        float w2 = clamp(0.050 + dist * 0.0014, 0.050, 0.16);
        float edit_line = (1.0 - smoothstep(w2 * 0.45, w2, d2)) * (1.0 - smoothstep(55.0, 120.0, dist));
        col = mix(col, vec3(1.0, 0.34, 0.90), edit_line * 0.88);
    }

    // H tuşu: Estetik Soğuk → Sıcak (Mavi > Kırmızı) Ağırlık/Sertlik Isı Haritası + Tutulan Blokta 3B Ağırlık Merkezi (CoM)
    if (!is_water && dbg_view == 4) {
        float hm_fade = is_dynamic_body ? 1.0 : (1.0 - smoothstep(26.0, 52.0, dist));
        if (hm_fade > 0.01) {
            float w_norm = 0.50;
            if (is_snow_mat || is_leaf_mat) {
                w_norm = 0.05; // Derin Soğuk Mavi (çok hafif: kar/yaprak)
            } else if (is_wood_mat || is_ice_mat) {
                w_norm = 0.24; // Buz Mavisi / Gökmavi (odun/buz)
            } else if (is_grass_mat) {
                w_norm = 0.42; // Yumuşak Deniz Turkuazı (çimen)
            } else if (is_dirt_mat || is_sand_mat || is_black_sand) {
                w_norm = 0.62; // Sıcak Amber / Altın (toprak/kum)
            } else if (mat_id == 29u) {
                w_norm = 0.78; // Canlı Mercan Turuncu (kumtaşı)
            } else if (mat_id == 4u) {
                w_norm = 0.99; // Derin Koyu Kırmızı (bazalt)
            } else if (is_rock_mat || mat_id == 8u) {
                w_norm = 0.90; // Parlak Sıcak Kırmızı (taş)
            }
            // Estetik 5-duraklı Mavi -> Buz Mavisi -> Yumuşak Turkuaz -> Altın Amber -> Sıcak Kırmızı skalası
            vec3 c0 = vec3(0.11, 0.24, 0.88); // Derin soğuk mavi
            vec3 c1 = vec3(0.09, 0.62, 0.92); // Gökmavi / buz mavisi
            vec3 c2 = vec3(0.20, 0.78, 0.58); // Yumuşak deniz yeşili
            vec3 c3 = vec3(0.96, 0.74, 0.16); // Sıcak altın amber
            vec3 c4 = vec3(0.92, 0.14, 0.14); // Sıcak kırmızı
            vec3 hm_col;
            if (w_norm < 0.25) {
                hm_col = mix(c0, c1, w_norm / 0.25);
            } else if (w_norm < 0.50) {
                hm_col = mix(c1, c2, (w_norm - 0.25) / 0.25);
            } else if (w_norm < 0.75) {
                hm_col = mix(c2, c3, (w_norm - 0.50) / 0.25);
            } else {
                hm_col = mix(c3, c4, (w_norm - 0.75) / 0.25);
            }
            col = mix(col, hm_col * (0.42 + 0.58 * v_ao), hm_fade * (is_dynamic_body ? 0.86 : 0.76));

            // Dinamik fiziksel bloklarda (özellikle elde tutulan blokta) renkli 3B Ağırlık Merkezi (CoM) eksenleri & hedef halkası!
            if (is_dynamic_body) {
                vec3 ac = abs(v_com_rel);
                float plane_x = 1.0 - smoothstep(0.014, 0.032, ac.x);
                float plane_y = 1.0 - smoothstep(0.014, 0.032, ac.y);
                float plane_z = 1.0 - smoothstep(0.014, 0.032, ac.z);
                vec3 axis_rgb = vec3(1.0, 0.24, 0.22) * plane_x
                              + vec3(0.24, 0.96, 0.42) * plane_y
                              + vec3(0.20, 0.78, 1.0) * plane_z;
                float axis_a = clamp(max(max(plane_x, plane_y), plane_z), 0.0, 1.0);
                // CoM eksenlerinin yüzeyi deldiği noktalarda parlak altın-turuncu hedef çekirdeği + dış halka
                float pin_xy = length(v_com_rel.xy);
                float pin_xz = length(v_com_rel.xz);
                float pin_yz = length(v_com_rel.yz);
                float min_pin = min(min(pin_xy, pin_xz), pin_yz);
                float com_dot = 1.0 - smoothstep(0.038, 0.075, min_pin);
                float com_ring = (1.0 - smoothstep(0.088, 0.125, min_pin)) * smoothstep(0.062, 0.082, min_pin);
                float com_strength = is_held_body ? 1.0 : 0.75;
                col = mix(col, axis_rgb, axis_a * 0.52 * com_strength);
                vec3 core_col = mix(vec3(1.0, 0.56, 0.08), vec3(1.0, 0.96, 0.72), com_ring);
                col = mix(col, core_col, clamp(com_dot + com_ring * 0.92, 0.0, 0.98) * com_strength);
            }

            // Tutulan bloğun gerçek temas/aşınma bandını sabit (yanıp sönmeyen), AO-uyumlu ve voksel-ızgaralı vurgula
            if (scene.brush_sphere.w < -0.05 && (is_held_body || !is_dynamic_body)) {
                float raw_w = -scene.brush_sphere.w;
                bool is_touching = (raw_w < 50.0);
                float fallback_r = is_touching ? raw_w : (raw_w - 100.0);
                vec2 he_xz = (scene.point_light_meta.y > 0.02 && scene.point_light_meta.w > 0.02)
                    ? scene.point_light_meta.yw
                    : vec2(fallback_r);
                float band_y = (scene.point_light_meta.z > 0.02) ? scene.point_light_meta.z : 0.18;

                vec3 sample_rel = v_rel_pos;
                if (!is_held_body) {
                    vec3 cell_idx = floor(v_tex_pos - raw_n * 0.25);
                    sample_rel = v_rel_pos + ((cell_idx + 0.5) - v_tex_pos) * v_voxel_m;
                }
                vec3 d = sample_rel - scene.brush_sphere.xyz;

                vec2 q_xz = abs(d.xz) - he_xz;
                float sdf_xz = length(max(q_xz, 0.0)) + min(max(q_xz.x, q_xz.y), 0.0);

                vec3 fv_w = fract(v_tex_pos);
                vec3 ed_w = min(fv_w, 1.0 - fv_w);
                float min_e_w = (abs(raw_n.y) > 0.5)
                    ? min(ed_w.x, ed_w.z)
                    : ((abs(raw_n.x) > 0.5) ? min(ed_w.y, ed_w.z) : min(ed_w.x, ed_w.y));
                float vox_grid = 1.0 - smoothstep(0.03, 0.11, min_e_w);

                float mask = 0.0;
                float edge_rim = 0.0;
                if (is_held_body) {
                    float vert_band = smoothstep(-0.10, -0.02, d.y) * (1.0 - smoothstep(band_y * 0.65, band_y + 0.04, d.y));
                    float non_top = 1.0 - smoothstep(0.35, 0.72, n.y);
                    float foot_in = 1.0 - smoothstep(-0.02, 0.04, sdf_xz);
                    mask = vert_band * non_top * (is_touching ? foot_in : (1.0 - smoothstep(0.08, 0.22, length(d))));
                    edge_rim = smoothstep(band_y * 0.45, band_y, d.y) * (1.0 - smoothstep(band_y, band_y + 0.04, d.y));
                } else if (is_touching) {
                    float up_face = smoothstep(0.30, 0.65, n.y);
                    float plane_band = 1.0 - smoothstep(0.10, 0.22, abs(d.y));
                    float foot_in = 1.0 - smoothstep(-0.02, 0.03, sdf_xz);
                    edge_rim = (1.0 - smoothstep(0.0, 0.065, abs(sdf_xz))) * step(sdf_xz, 0.03);
                    mask = up_face * plane_band * foot_in;
                }

                if (mask > 0.01) {
                    float shade = (0.42 + 0.58 * v_ao) * (0.78 + 0.22 * clamp(n.y, -0.3, 1.0));
                    vec3 wear_tint = is_touching ? vec3(0.76, 0.14, 0.08) : vec3(0.72, 0.34, 0.10);
                    vec3 rim_tint  = is_touching ? vec3(0.92, 0.28, 0.14) : vec3(0.84, 0.46, 0.16);
                    float fill_a = is_touching ? (is_held_body ? 0.52 : 0.36) : 0.28;
                    float strength = clamp(fill_a + vox_grid * 0.14 + edge_rim * 0.32, 0.0, 0.80) * mask;
                    vec3 target_c = mix(wear_tint, rim_tint, clamp(edge_rim * 0.75 + vox_grid * 0.30, 0.0, 1.0)) * shade;
                    col = mix(col, target_c, strength);
                }
            }
        }
    }

    // Hata ayıklama görünümünde aktif (uyanık) fizik cisimleri yeşil, uyuyanlar camgöbeği gösterilir.
    if (!is_water && is_dynamic_body && dbg_view == 3) {
        float body_lum = clamp(dot(col, vec3(0.299, 0.587, 0.114)), 0.0, 1.6);
        if (is_active_body) {
            float active_pulse = 0.45 + 0.55 * pow(max(0.0, sin(time * 4.2)), 2.0);
            vec3 active_green = vec3(0.10, 1.0, 0.34);
            vec3 green_col = active_green * (0.32 + 0.72 * body_lum);
            col = mix(col, green_col, 0.52 + 0.30 * active_pulse);
            col += active_green * (0.16 * active_pulse) * (0.35 + 0.65 * v_ao);
        } else {
            vec3 passive_cyan = vec3(0.18, 0.72, 1.0);
            vec3 cyan_col = passive_cyan * (0.36 + 0.68 * body_lum);
            col = mix(col, cyan_col, 0.46);
            col += passive_cyan * 0.05 * (0.35 + 0.65 * v_ao);
        }
    }

    // Gravity Gun ile tutulan blokta yumuşak, nabız atan enerji kenar parlaması (taşıma geri bildirimi)
    if (!is_water && is_held_body) {
        float held_rim = pow(1.0 - clamp(abs(dot(n, view_dir)), 0.0, 1.0), 2.6);
        float held_pulse = 0.78 + 0.22 * sin(time * 4.5);
        col += vec3(0.16, 0.48, 0.72) * held_rim * held_pulse * 0.85;
    }

    // Tutulan (10.0) veya bakılan (30.0) fiziksel bloğun / tek bütün meşalenin yalnızca gerçek 3B dış silüetini
    // post_process'te beyaz outline olarak çizmek için alpha işareti (zemin temas yüzeyi hariç tutulur).
    vec3 ent_rel = (v_world_pos - cam_pos) - scene.brush_sphere.xyz;
    vec3 ent_he = scene.point_light_meta.yzw;
    bool is_hovered_entity = (scene.brush_sphere.w > 2.55 && scene.brush_sphere.w < 2.75)
        && abs(ent_rel.x) <= ent_he.x + 0.004
        && abs(ent_rel.z) <= ent_he.z + 0.004
        && ent_rel.y >= -ent_he.y + 0.004
        && ent_rel.y <= ent_he.y + 0.008;
    if (!is_water) {
        if (is_held_body) {
            out_alpha = 10.0;
        } else if (is_hovered_body || is_hovered_entity) {
            out_alpha = 30.0;
        }
    }

    // Doğrudan lineer HDR çıkışı (`post_process.frag` Bloom + Auto-Exposure + ACES + Gamma + FXAA uygular!)
    out_color = vec4(max(col, vec3(0.0)), out_alpha);
}
