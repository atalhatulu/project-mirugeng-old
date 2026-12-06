#version 460

layout(location = 0) in vec3 v_rel_pos;
layout(location = 1) in vec3 v_normal;
layout(location = 2) in vec3 v_color;
layout(location = 3) in float v_ao;
layout(location = 4) flat in uint v_flags;
layout(location = 5) flat in float v_voxel_m;
layout(location = 6) flat in uint v_fade_raw;
layout(location = 7) flat in float v_flash;
layout(location = 8) in vec3 v_tex_pos;

layout(std140, set = 0, binding = 0) uniform SceneUBO {
    mat4 view_proj;
    mat4 inv_view_proj;
    mat4 light_vp[2];
    vec4 cam_pos_time;
    vec4 sun_dir_intensity;
    vec4 fog_color_density;
    vec4 screen_hud_params; // z: hud_enabled, w: wireframe (1/0)
    vec4 shadow_params;     // x: c0_dist, y: c1_dist, z: shadow_enabled (1/0), w: 1.0/shadow_res
    vec4 planet_seed_params; // z: debug_lod_colors (1/0)
    vec4 brush_sphere;
    vec4 weather_params;    // x: rain, y: snow, z: wetness, w: snow_cover
    vec4 wind_params;       // x: wind_x, y: wind_z, z: precip_time, w: lightning_flash
} scene;

layout(set = 0, binding = 2) uniform sampler2DArrayShadow shadow_map;

layout(push_constant) uniform ChunkPush {
    vec4 origin_scale;
    uvec4 cascade_pad; // y: 0 = opak (hızlı yol), alt 16 bit = lod_fade, bit 16 = fade_out (ters Bayer)
} pc;

layout(location = 0) out vec4 out_color;

float bayer4x4_lod(ivec2 p) {
    const float M[16] = float[16](
         0.0,  8.0,  2.0, 10.0,
        12.0,  4.0, 14.0,  6.0,
         3.0, 11.0,  1.0,  9.0,
        15.0,  7.0, 13.0,  5.0
    );
    return (M[(p.x & 3) + ((p.y & 3) << 2)] + 0.5) / 16.0;
}

float hash21(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

float noise2(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    float a = hash21(i);
    float b = hash21(i + vec2(1.0, 0.0));
    float c = hash21(i + vec2(0.0, 1.0));
    float d = hash21(i + vec2(1.0, 1.0));
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

// Devasa bulut katmanının arazi ve su yüzeyine düşürdüğü hareketli gölge (volumetric_clouds.frag 1450..3050 m, cov=0.62 ile %100 senkron!)
float compute_cloud_shadow(vec3 world_pos, vec3 light_dir, float time) {
    float height_fade = smoothstep(2600.0, 1750.0, world_pos.y);
    if (height_fade <= 0.001) {
        return 1.0;
    }
    // Bulut çekirdek yüksekliği (~2100 m) yönünde güneş ışını projeksiyonu (volumetric_clouds.frag ile %100 senkron!)
    float t_up = max(2100.0 - world_pos.y, 0.0) / max(light_dir.y, 0.14);
    vec2 hit_xz = world_pos.xz + light_dir.xz * t_up + vec2(time * 28.0, time * 13.0);
    vec2 w = vec2(
        noise2(hit_xz * 0.00068 + vec2(5.2, -3.7)) - 0.5,
        noise2(hit_xz * 0.00068 + vec2(-8.1, 6.4)) - 0.5
    ) * 310.0;
    vec2 p = hit_xz + w;
    float n0 = noise2(p * 0.00088);
    float n1 = noise2(p * 0.00210 + vec2(17.3, -9.1));
    float n2 = noise2(p * 0.00480 + vec2(-5.4, 23.7));
    float macro = n0 * 0.60 + n1 * 0.28 + n2 * 0.12;
    float overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);
    float th = 0.41 - overcast * 0.23;
    float cover = smoothstep(th, th + 0.20, macro) * height_fade;
    // Bütün olarak belirgin hareketli bulut gölgeleri (güneş ışığının %80'ini keser!)
    return mix(1.0, 0.20, cover);
}

float hash31f(vec3 p) {
    p = fract(p * 0.1031);
    p += dot(p, p.yzx + 33.33);
    return fract((p.x + p.y) * p.z);
}

float vnoise3(vec3 p) {
    vec3 i = floor(p);
    vec3 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    float n000 = hash31f(i + vec3(0.0, 0.0, 0.0));
    float n100 = hash31f(i + vec3(1.0, 0.0, 0.0));
    float n010 = hash31f(i + vec3(0.0, 1.0, 0.0));
    float n110 = hash31f(i + vec3(1.0, 1.0, 0.0));
    float n001 = hash31f(i + vec3(0.0, 0.0, 1.0));
    float n101 = hash31f(i + vec3(1.0, 0.0, 1.0));
    float n011 = hash31f(i + vec3(0.0, 1.0, 1.0));
    float n111 = hash31f(i + vec3(1.0, 1.0, 1.0));
    float x00 = mix(n000, n100, f.x);
    float x10 = mix(n010, n110, f.x);
    float x01 = mix(n001, n101, f.x);
    float x11 = mix(n011, n111, f.x);
    return mix(mix(x00, x10, f.y), mix(x01, x11, f.y), f.z);
}

float hash31(ivec3 p) {
    uvec3 u = uvec3(p);
    uint n = u.x * 374761393u + u.y * 668265263u + u.z * 2147483647u;
    n = (n ^ (n >> 13u)) * 1274126177u;
    n = n ^ (n >> 16u);
    return float(n & 0xFFFFu) / 32767.5 - 1.0;
}

vec3 sky_gradient(vec3 rd, vec3 light_dir) {
    vec3 real_sun = normalize(scene.sun_dir_intensity.xyz);
    float day_t = smoothstep(-0.10, 0.24, real_sun.y);
    float sunset_t = smoothstep(-0.22, 0.06, real_sun.y) * (1.0 - smoothstep(0.12, 0.44, real_sun.y));
    float overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);

    const vec3 tau_R = vec3(0.055, 0.130, 0.310);
    const float tau_M = 0.042;
    const float g_mie = 0.76;
    float up_t = clamp(rd.y, 0.0, 1.0);
    float air_view = 1.0 / (up_t + 0.068);
    float air_sun = 1.0 / (max(real_sun.y, 0.0) + 0.068);
    vec3 sun_trans = exp(-(tau_R + vec3(tau_M)) * air_sun);
    vec3 view_trans = exp(-(tau_R + vec3(tau_M)) * air_view);

    float cos_th = dot(rd, real_sun);
    float ray_phase = 0.75 * (1.0 + cos_th * cos_th);
    float hg_mie = (1.0 - g_mie * g_mie) / (4.0 * 3.14159265 * pow(max(1.0 + g_mie * g_mie - 2.0 * g_mie * cos_th, 0.01), 1.5));

    vec3 rayleigh_col = vec3(0.18, 0.42, 0.88) * (1.0 - view_trans) * ray_phase * (0.45 + 0.55 * sun_trans);
    vec3 horizon = clamp(scene.fog_color_density.xyz, 0.0, 1.0);
    vec3 golden_hor = mix(vec3(1.00, 0.48, 0.20), vec3(0.56, 0.32, 0.50), smoothstep(0.35, -0.45, cos_th));
    horizon = mix(horizon, mix(horizon, golden_hor, 0.62), sunset_t);

    vec3 zenith_day = mix(vec3(0.12, 0.32, 0.74), vec3(0.14, 0.22, 0.52), sunset_t);
    vec3 zenith_night = vec3(0.0018, 0.0038, 0.011);
    vec3 zenith = mix(zenith_night, zenith_day, day_t);

    vec3 col = mix(horizon, zenith, pow(up_t, 0.50));
    col = mix(col, max(col, rayleigh_col), day_t * 0.55);
    col += mix(vec3(0.95, 0.76, 0.48), vec3(1.05, 0.48, 0.20), sunset_t)
         * clamp(hg_mie * 0.16, 0.0, 1.2) * day_t * (1.0 - overcast * 0.80);

    float sdot = max(dot(rd, light_dir), 0.0);
    vec3 glint_col = mix(vec3(0.22, 0.32, 0.56), mix(vec3(1.0, 0.78, 0.45), vec3(1.0, 0.48, 0.20), sunset_t), day_t);
    col += glint_col * pow(sdot, 24.0) * mix(0.14, 0.55, day_t) * (1.0 - overcast * 0.78);
    col = mix(col, mix(vec3(0.018, 0.022, 0.034), vec3(0.22, 0.25, 0.30), day_t), overcast * 0.65);
    col += vec3(0.55, 0.72, 1.0) * scene.wind_params.w * 0.75;
    return col;
}

// 5-ornekli dondurulmus donanim PCF (su icin 1-tap hizli yol; egim ve gunes acisina duyarli bias)
float sample_cascade_pcf(int ci, vec3 world_pos, vec3 normal, vec3 light_dir, float ndotl, bool fast_water) {
    float sun_slope = clamp(1.0 - max(dot(normal, light_dir), 0.0), 0.0, 1.0);
    float texel_world = (ci == 0) ? (104.0 / 2048.0) : (800.0 / 2048.0);
    float n_bias = max(texel_world * 1.15, v_voxel_m * 0.34) * (0.65 + 1.15 * sun_slope);
    vec3 p_bias = world_pos + normal * n_bias + light_dir * (n_bias * 0.30);
    vec4 ls = scene.light_vp[ci] * vec4(p_bias, 1.0);
    vec3 proj = ls.xyz / ls.w;
    vec2 uv = proj.xy * 0.5 + 0.5;
    float d_bias = ((ci == 0) ? 0.00024 : 0.00052) * (1.0 + 1.6 * sun_slope);
    float depth = proj.z - d_bias;
    if (uv.x <= 0.002 || uv.x >= 0.998 || uv.y <= 0.002 || uv.y >= 0.998 || depth <= 0.0 || depth >= 1.0) {
        return 1.0;
    }

    if (fast_water) {
        return texture(shadow_map, vec4(uv, float(ci), depth));
    }

    float texel = scene.shadow_params.w * ((ci == 0) ? 1.15 : 1.35);
    const vec2 ROT_OFF[4] = vec2[4](
        vec2(-0.70, -0.30),
        vec2( 0.70,  0.30),
        vec2(-0.30,  0.70),
        vec2( 0.30, -0.70)
    );
    float sum = texture(shadow_map, vec4(uv, float(ci), depth));
    for (int k = 0; k < 4; ++k) {
        sum += texture(shadow_map, vec4(uv + ROT_OFF[k] * texel, float(ci), depth));
    }
    return sum * 0.2;
}

float compute_csm_shadow(vec3 world_pos, vec3 normal, vec3 light_dir, float ndotl, float dist, bool is_water) {
    if (scene.shadow_params.z < 0.5 || light_dir.y < 0.06) {
        return 1.0;
    }
    float c0_end = scene.shadow_params.x;
    float c1_end = scene.shadow_params.y;
    if (dist > c1_end) {
        return 1.0;
    }
    float horizon_fade = smoothstep(0.06, 0.14, light_dir.y);
    float s;
    if (is_water) {
        int ci = (dist < c0_end) ? 0 : 1;
        s = sample_cascade_pcf(ci, world_pos, normal, light_dir, ndotl, true);
        if (ci == 1) {
            float far_fade = smoothstep(c1_end * 0.82, c1_end, dist);
            s = mix(s, 1.0, far_fade);
        }
    } else if (dist < c0_end * 0.84) {
        s = sample_cascade_pcf(0, world_pos, normal, light_dir, ndotl, false);
    } else if (dist < c0_end) {
        float s0 = sample_cascade_pcf(0, world_pos, normal, light_dir, ndotl, false);
        float s1 = sample_cascade_pcf(1, world_pos, normal, light_dir, ndotl, false);
        float t = smoothstep(c0_end * 0.84, c0_end, dist);
        s = mix(s0, s1, t);
    } else {
        float s1 = sample_cascade_pcf(1, world_pos, normal, light_dir, ndotl, false);
        float far_fade = smoothstep(c1_end * 0.82, c1_end, dist);
        s = mix(s1, 1.0, far_fade);
    }
    return mix(1.0, s, horizon_fade);
}

void main() {
    // F2 Greedy Meshing Tel Kafesi (Referans Gorsel 2): eksen renkli net cizgiler!
    if (scene.screen_hud_params.w > 0.5) {
        vec3 axis_col = abs(v_normal.y) > 0.5
            ? vec3(0.18, 0.65, 1.0)
            : (abs(v_normal.x) > 0.5 ? vec3(1.0, 0.32, 0.18) : vec3(0.22, 0.96, 0.42));
        out_color = vec4(axis_col, 1.0);
        return;
    }

    // Geçici LOD geçişi: çıkan (fade_out) chunk ASLA şeffaf delik açmaz (aksi halde alttan gökyüzü şeridi görünür!).
    // Yalnızca yeni gelen (fade_in) chunk, altındaki eski chunk tam opak kalırken üzerine yumuşakça yerleşir!
    uint fade_raw = v_fade_raw;
    if (fade_raw != 0u) {
        bool fade_out = (fade_raw & 0x10000u) != 0u;
        if (!fade_out) {
            float lod_fade = float(fade_raw & 0xFFFFu) / 65535.0;
            float bayer = bayer4x4_lod(ivec2(gl_FragCoord.xy));
            if (bayer >= lod_fade) {
                discard;
            }
        }
    }

    vec3 cam_pos = scene.cam_pos_time.xyz;
    vec3 v_world_pos = v_rel_pos + cam_pos;
    // Yüksek yörüngede (> 140 km) yerel 75 km gezegen LOD'ları küresel yörünge görünümüne devredilir
    if (cam_pos.y > 140000.0) {
        discard;
    }
    // Kare chunk sınırı yerine pürüzsüz dairesel gezegen ufku eritmesi (LOD 9 yarıçapı 36.8 km'nin kesinlikle içinde!)
    float horiz_d = length(v_rel_pos.xz);
    float high_alt_t = smoothstep(4000.0, 22000.0, cam_pos.y);
    if (high_alt_t > 0.001) {
        // 19..33 km dairesel Bayer eritmesi (36.8 km kare kenarı asla görünmez!)
        float r_fade = 1.0 - smoothstep(19000.0, 33000.0, horiz_d);
        float alt_fade = 1.0 - smoothstep(48000.0, 115000.0, cam_pos.y);
        float keep_prob = mix(1.0, r_fade * alt_fade, high_alt_t);
        if (keep_prob < 0.999) {
            float b_orb = bayer4x4_lod(ivec2(gl_FragCoord.xy));
            if (b_orb >= keep_prob) {
                discard;
            }
        }
    }
    float time = scene.cam_pos_time.w;
    vec3 to_frag = v_rel_pos;
    float dist = length(to_frag);
    vec3 view_dir = -to_frag / max(dist, 0.001);
    vec3 sun_dir = normalize(scene.sun_dir_intensity.xyz);
    float sun_int = scene.sun_dir_intensity.w;
    vec3 n = normalize(v_normal);
    bool is_water = (v_flags & 1u) != 0u;
    bool is_underside = (!gl_FrontFacing && !is_water);
    if (is_underside) {
        n = -n;
    }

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
            // 3. Voksel İçi Yerel UV Izgarası
            float v_sz_u = max(v_voxel_m, 0.125);
            vec3 f_uv = fract((v_tex_pos - n * (v_sz_u * 0.01)) / v_sz_u);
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
    bool is_foliage = (v_flags & 4u) != 0u;
    bool is_smooth = (v_flags & 8u) != 0u;

    // 3B prosedürel yüzey dokusu + uzak LOD'larda 12.5 cm / 25 cm alt-voksel (sub-voxel) bölünmesi!
    float sub_vox = (v_voxel_m > 0.18) ? clamp(v_voxel_m * 0.25, 0.125, 0.50) : max(v_voxel_m, 0.125);
    vec3 sample_p = v_tex_pos - n * (v_voxel_m * 0.25);
    ivec3 vox_cell = ivec3(floor(sample_p / sub_vox));
    float cell_rnd = hash31(vox_cell);
    // Mesafeye bağlı çok-ölçekli doku sönümlemesi (detail_near <= 0.005 iken pahalı 7x vnoise3 atlanır!)
    float detail_near = exp(-dist * 0.016);
    float detail_mid = exp(-dist * 0.0018);
    float detail_far = exp(-dist * 0.00016);
    bool do_detail_noise = (!is_water && !is_emissive && detail_near > 0.005);

    float fine_rnd = 0.0;
    float n_alpine = 0.5;
    float n_macro = 0.5;
    float n_med = 0.5;
    float n_fine = 0.5;
    float n_micro = 0.5;
    float n_ridge_detail = 0.5;
    float n_ridge_crag = 0.5;
    if (!is_water && !is_emissive) {
        // Ucuz 2D noise2 tüm mesafelerde aktif -> 331 m'de sert dikiş yok ve uzak dağlar plastik görünmez
        n_alpine = noise2(v_tex_pos.xz * 0.042 + vec2(v_tex_pos.y * 0.017, -v_tex_pos.y * 0.013));
        n_macro = noise2(v_tex_pos.xz * 0.18 + vec2(v_tex_pos.y * 0.073, -v_tex_pos.y * 0.059));
        if (detail_far > 0.01) {
            n_ridge_detail = noise2(v_tex_pos.xz * 0.42 + vec2(-3.1 + v_tex_pos.y * 0.16, 5.7 - v_tex_pos.y * 0.14));
            n_ridge_crag = noise2(v_tex_pos.xz * 0.11 + vec2(7.3 + v_tex_pos.y * 0.045, -4.1 - v_tex_pos.y * 0.037));
        }
    }
    if (do_detail_noise) {
        ivec3 fine_cell = ivec3(floor(sample_p / sub_vox));
        fine_rnd = hash31(fine_cell + ivec3(31, 17, 53));
        n_med = vnoise3(v_tex_pos * 1.45);
        n_fine = vnoise3(v_tex_pos * 8.5);
        n_micro = vnoise3(v_tex_pos * 24.0);
    }

    // Kesin mat_id tabanlı malzeme sınıflandırması (v_flags bit 8..15)
    uint mat_id = (v_flags >> 8u) & 0xFFu;
    bool is_grass_mat = (mat_id == 1u || mat_id == 11u || mat_id == 15u || mat_id == 16u || mat_id == 25u || mat_id == 26u || mat_id == 28u);
    bool is_dirt_mat = (mat_id == 2u || mat_id == 27u);
    bool is_snow_mat = (mat_id == 10u);
    bool is_ice_mat = (mat_id == 32u);
    bool is_sand_mat = (mat_id == 5u);
    bool is_black_sand = (mat_id == 17u || mat_id == 18u);
    bool is_wood_mat = (mat_id == 6u || mat_id == 19u);
    bool is_leaf_mat = is_foliage || (mat_id == 7u || mat_id == 12u || mat_id == 13u || mat_id == 14u || mat_id == 20u || mat_id == 21u || mat_id == 23u || mat_id == 30u);
    bool is_moss_stone = (mat_id == 22u);
    bool is_red_sandstone = (mat_id == 29u);

    vec3 tex_col = v_color;
    float bump_x = 0.0;
    float bump_z = 0.0;
    float sparkle = 0.0;
    float wet_spec = 0.0;
    float mat_spec = 0.0;

    if (!is_water && !is_emissive) {
        // Her LOD voksel boyutuna uyarlanan prosedürel blok renk gürültüsü (12.5 cm -> 64 m tekdüzeliği kırar!)
        float v_sz = max(v_voxel_m, 0.125);
        ivec3 lod_cell = ivec3(floor((v_tex_pos - n * (v_sz * 0.12)) / v_sz));
        float lod_rnd = hash31(lod_cell);
        float lod_hue = hash31(lod_cell + ivec3(17, -31, 43));

        // Doğal makro renk dalgalanması (uzak LOD dağlarında da zengin ton geçişi!)
        tex_col *= mix(1.0, 0.85 + 0.30 * n_macro, 0.72 * detail_mid);
        tex_col *= mix(1.0, 0.88 + 0.24 * n_alpine, 0.65 * detail_far);

        // Voksel başına ince değer + sıcak/soğuk ton varyasyonu (kübik mikro-voksel kimliğini belirginleştirir!)
        vec3 hue_tint = mix(vec3(0.96, 1.01, 1.03), vec3(1.04, 1.00, 0.95), lod_hue * 0.5 + 0.5);
        tex_col *= hue_tint * (1.0 + lod_rnd * 0.06 * max(detail_far, 0.35));
        tex_col *= (1.0 + cell_rnd * 0.065 * detail_mid + fine_rnd * 0.025 * exp(-dist * 0.004));

        // 8x8 prosedürel voksel texel koordinatı (yakın/orta mesafede düz plastik görüntüyü kırar, 0 vnoise3)
        vec2 face_coord = abs(n.y) > 0.5
            ? (sample_p.xz / sub_vox)
            : (abs(n.x) > 0.5 ? (sample_p.zy / sub_vox) : (sample_p.xy / sub_vox));
        vec2 face_uv = fract(face_coord);
        float tx_blend = (!is_smooth && detail_near > 0.01) ? smoothstep(0.01, 0.28, detail_near) : 0.0;
        float tx_rnd = 0.5;
        float tx_rnd2 = 0.5;
        vec2 tx_cell = vec2(0.0);
        if (tx_blend > 0.005) {
            tx_cell = floor(face_coord * 8.0);
            tx_rnd = hash21(tx_cell);
            tx_rnd2 = hash21(tx_cell + vec2(37.0, 91.0));
        }

        // Dik yan yüzlerde yatay jeolojik katmanlaşma (stratified voxel bands!)
        if (abs(n.y) < 0.5) {
            float y_band = sin(v_world_pos.y * 0.55 + n_alpine * 3.8) * 0.5 + 0.5;
            float fine_band = sin(v_world_pos.y * 2.4 + n_macro * 2.5) * 0.5 + 0.5;
            tex_col *= mix(1.0, 0.86 + 0.24 * mix(y_band, fine_band, 0.35 * detail_mid), 0.70 * detail_far);
        }

        if (is_black_sand) {
            // İzlanda siyah volkanik kumu & ıslak çakıl: ince bazalt tanesi + yüksek göl/akarsu/deniz kıyısında ıslak parlama!
            float grain = (n_micro - 0.5) * 0.36 + (n_fine - 0.5) * 0.20;
            tex_col *= (1.0 + grain * detail_near);
            float sea_wet = smoothstep(67.2, 64.1, v_world_pos.y);
            float wetness = (mat_id == 18u) ? max(sea_wet, 0.76) : sea_wet;
            tex_col *= mix(1.0, 0.70, wetness);
            wet_spec = wetness * 0.62;
            bump_x = (n_fine - 0.5) * 0.16 * detail_near;
            bump_z = (n_micro - 0.5) * 0.16 * detail_near;
        } else if (is_grass_mat) {
            // Doğal çayır yeşili + 8x8 keskin çim texelleri + yan yüzde organik sarkan çim/toprak katmanı!
            float tuft = (n_fine * 0.6 + n_micro * 0.4) - 0.5;
            float far_grass_t = smoothstep(50.0, 160.0, dist);
            float wind_wave = sin(v_world_pos.x * 0.09 + v_world_pos.z * 0.06 + time * 1.65 + n_macro * 1.8) * 0.5 + 0.5;
            float horizon_blades = do_detail_noise
                ? (vnoise3(vec3(v_world_pos.x * 0.85, 0.0, v_world_pos.z * 0.85)) - 0.5) * 0.18
                : 0.0;
            float clover_n = mix(n_macro, n_med, clamp(detail_near * 4.0, 0.0, 1.0));
            vec3 clover_tint = mix(vec3(0.92, 1.06, 0.86), vec3(1.10, 1.02, 0.82), smoothstep(0.35, 0.75, clover_n));
            tex_col *= clover_tint * 1.26;
            tex_col *= (1.0 + (n_med - 0.5) * 0.14 * detail_near + tuft * 0.24 * detail_near);
            tex_col *= mix(1.0, (0.89 + 0.20 * wind_wave) * (1.0 + horizon_blades * detail_near), far_grass_t);
            if (tx_blend > 0.005) {
                if (n.y > 0.5) {
                    // Üst yüzey: belirgin 8x8 çim yaprağı texel kontrastı (sıcak uçlar + serin taban)
                    vec3 texel_col = tex_col * mix(0.84, 1.24, tx_rnd);
                    if (tx_rnd2 > 0.82) {
                        texel_col *= vec3(1.12, 1.16, 0.86);
                    }
                    tex_col = mix(tex_col, texel_col, tx_blend);
                } else if (abs(n.y) < 0.5) {
                    // Yan yüzey: üst ~%35 organik zikzaklı sarkan yeşil çim kenarı, altı 8x8 dokulu toprak!
                    float rim = 0.62 + 0.14 * sin(tx_cell.x * 1.85 + float(vox_cell.x + vox_cell.z) * 1.7);
                    vec3 dirt_side = vec3(0.38, 0.28, 0.19) * mix(0.84, 1.20, tx_rnd);
                    if (tx_rnd2 > 0.86) {
                        dirt_side *= 1.18;
                    }
                    vec3 grass_rim = tex_col * mix(0.86, 1.18, tx_rnd);
                    vec3 side_col = (face_uv.y >= rim) ? grass_rim : dirt_side;
                    tex_col = mix(tex_col, side_col, tx_blend);
                }
            }
            bump_x = (n_fine - 0.5) * 0.20 * detail_near + cell_rnd * 0.06 * detail_mid + (tx_rnd - 0.5) * 0.10 * tx_blend;
            bump_z = (n_micro - 0.5) * 0.20 * detail_near - cell_rnd * 0.06 * detail_mid + (tx_rnd2 - 0.5) * 0.10 * tx_blend;
        } else if (is_dirt_mat) {
            // Toprak / tundra zemini: 8x8 organik turba tanecikleri + aralarda açık çakıl/kök pikselleri
            float loam = (n_fine * 0.55 + n_micro * 0.45) - 0.5;
            tex_col *= 1.22 * (1.0 + loam * 0.22 * detail_near + (n_macro - 0.5) * 0.16 * detail_mid);
            if (tx_blend > 0.005) {
                vec3 dirt_tx = tex_col * mix(0.82, 1.20, tx_rnd);
                if (tx_rnd2 > 0.85) {
                    dirt_tx *= vec3(1.22, 1.18, 1.10);
                }
                tex_col = mix(tex_col, dirt_tx, tx_blend);
            }
            bump_x = (n_fine - 0.5) * 0.18 * detail_near + (tx_rnd - 0.5) * 0.10 * tx_blend;
            bump_z = (n_micro - 0.5) * 0.18 * detail_near + (tx_rnd2 - 0.5) * 0.10 * tx_blend;
        } else if (is_snow_mat) {
            // Alp karı: rüzgar dalgası + soğuk mavi gölge kırılımı + keskin buz kristali parıltısı!
            float drift = sin(v_world_pos.x * 0.35 + v_world_pos.z * 0.22 + n_alpine * 4.0) * 0.5 + 0.5;
            float sastrugi = sin(v_world_pos.x * 1.6 - v_world_pos.z * 1.1 + n_macro * 3.2) * 0.5 + 0.5;
            tex_col = mix(tex_col * vec3(0.84, 0.91, 1.04), tex_col * 1.04, drift * 0.52 * detail_far);
            tex_col *= mix(0.95, 1.04, sastrugi * detail_near);
            // Dik karlı yamaçlarda rüzgarın süpürdüğü kayalık doku benekleri (uzak zirvelerde ultra detay!)
            float rock_peek = smoothstep(0.68, 0.42, n.y) * smoothstep(0.46, 0.72, n_ridge_crag * 0.65 + n_ridge_detail * 0.35);
            tex_col = mix(tex_col, vec3(0.32, 0.35, 0.40), rock_peek * 0.68 * detail_far);
            // İnce kar-kristal kabartması + 8x8 kar tanesi parıltısı
            float grain_far = (n_ridge_detail - 0.5) * 0.16 * detail_far;
            tex_col *= (1.0 + grain_far);
            if (tx_blend > 0.005) {
                tex_col = mix(tex_col, tex_col * mix(0.93, 1.08, tx_rnd), tx_blend);
            }
            float glint_n = do_detail_noise ? vnoise3(v_world_pos * 38.0 + view_dir * 3.0) : 0.0;
            sparkle = smoothstep(0.82, 0.95, glint_n) * detail_near * 1.15;
            bump_x = (drift - 0.5) * 0.14 * detail_near + (sastrugi - 0.5) * 0.08 * detail_near + (n_ridge_detail - 0.5) * 0.28 * detail_far;
            bump_z = (n_ridge_crag - 0.5) * 0.28 * detail_far;
        } else if (is_ice_mat) {
            // Sıkıştırılmış buzul buzu (`PACKED_ICE`): saydam mavi damar, çatlak ve buzul parıltısı (kaya benekleri yok)
            float vein = smoothstep(0.32, 0.72, n_macro * 0.6 + n_ridge_detail * 0.4);
            tex_col = mix(tex_col * vec3(0.82, 0.93, 1.05), tex_col * 1.05, vein * detail_far);
            if (do_detail_noise) {
                float ice_cr = smoothstep(0.12, 0.015, abs(n_fine - 0.5));
                tex_col = mix(tex_col, vec3(0.92, 0.97, 1.00), ice_cr * 0.35 * detail_near);
            }
            mat_spec = 0.42;
            bump_x = (n_ridge_detail - 0.5) * 0.18 * detail_far + (n_fine - 0.5) * 0.14 * detail_near;
            bump_z = (n_ridge_crag - 0.5) * 0.18 * detail_far + (n_micro - 0.5) * 0.14 * detail_near;
        } else if (is_sand_mat) {
            // Altın kum: çift frekanslı rüzgar dalgası + kuvars parıltısı + su kenarında ıslak koyulaşma
            float ripple = sin(v_world_pos.x * 3.8 + v_world_pos.z * 1.1 + n_macro * 4.5) * 0.5 + 0.5;
            float fine_ripple = sin(v_world_pos.x * 11.5 - v_world_pos.z * 3.2 + n_fine * 2.0) * 0.5 + 0.5;
            float wetness = smoothstep(66.5, 64.1, v_world_pos.y);
            tex_col *= (0.91 + 0.16 * mix(ripple, fine_ripple, 0.30) * detail_near) * (0.93 + 0.14 * n_micro * detail_near);
            if (tx_blend > 0.005) {
                tex_col = mix(tex_col, tex_col * mix(0.88, 1.12, tx_rnd), tx_blend);
            }
            tex_col *= mix(1.0, 0.66, wetness);
            wet_spec = wetness * 0.44;
            float sand_glint = do_detail_noise ? vnoise3(v_world_pos * 44.0 + view_dir * 2.2) : 0.0;
            sparkle = smoothstep(0.88, 0.98, sand_glint) * detail_near * 0.42 * (1.0 - wetness);
            bump_x = (ripple - 0.5) * 0.18 * detail_near + (fine_ripple - 0.5) * 0.07 * detail_near;
            bump_z = (n_micro - 0.5) * 0.10 * detail_near;
        } else if (is_wood_mat) {
            if (mat_id == 19u) {
                // Huş gövdesi (`BIRCH_WOOD`): yatay koyu kabuk çizgileri + 8x8 siyah benekler
                float h_band = noise2(vec2(v_tex_pos.y * 7.5 + n_macro * 1.6, (v_tex_pos.x + v_tex_pos.z) * 1.8));
                float lenticel = smoothstep(0.68, 0.84, h_band) * (1.0 - abs(n.y) * 0.85);
                tex_col = mix(tex_col, vec3(0.22, 0.21, 0.20), lenticel * 0.72 * detail_mid);
                if (tx_blend > 0.005 && abs(n.y) < 0.5) {
                    float b_fleck = step(0.84, hash21(vec2(floor(tx_cell.x * 0.5), tx_cell.y)));
                    tex_col = mix(tex_col, vec3(0.18, 0.17, 0.16), b_fleck * 0.75 * tx_blend);
                }
                if (do_detail_noise) {
                    float bark_f = vnoise3(vec3(v_tex_pos.x * 16.0, v_tex_pos.y * 4.0, v_tex_pos.z * 16.0));
                    tex_col *= (0.92 + 0.16 * bark_f * detail_near);
                    bump_x = (h_band - 0.5) * 0.22 * detail_near;
                    bump_z = (bark_f - 0.5) * 0.14 * detail_near;
                }
            } else if (do_detail_noise) {
                // Doğal ağaç kabuğu / işlenmiş ahşap damarı: 8x8 dikey lif şeritleri + halka dokusu
                float bark_streak = vnoise3(vec3(v_tex_pos.x * 10.5, v_tex_pos.y * 1.8, v_tex_pos.z * 10.5));
                float fine_fiber = vnoise3(vec3(v_tex_pos.x * 26.0, v_tex_pos.y * 4.2, v_tex_pos.z * 26.0));
                float ring_grain = sin(length(v_tex_pos.xz) * 14.0 + bark_streak * 4.5) * 0.5 + 0.5;
                float grain = mix(bark_streak, ring_grain, abs(n.y) * 0.75);
                tex_col *= (0.88 + 0.30 * grain * detail_near) * (0.94 + 0.14 * fine_fiber * detail_near);
                if (tx_blend > 0.005) {
                    float bark_col_v = (abs(n.y) < 0.5)
                        ? hash21(vec2(tx_cell.x, floor(tx_cell.y * 0.35)))
                        : tx_rnd;
                    tex_col = mix(tex_col, tex_col * mix(0.80, 1.22, bark_col_v), tx_blend);
                }
                bump_x = (bark_streak - 0.5) * 0.24 * detail_near;
                bump_z = (fine_fiber - 0.5) * 0.20 * detail_near;
            } else {
                float far_bark = noise2(vec2(v_tex_pos.x * 4.5 + v_tex_pos.z * 4.5, v_tex_pos.y * 0.9));
                tex_col *= (0.88 + 0.24 * far_bark * detail_mid);
            }
        } else if (is_leaf_mat) {
            // Yapraklar (`LEAVES`, `BIRCH_LEAVES`, `AUTUMN_LEAVES`), çiçekler, mantar şapkası ve kaktüs (kaya çatlağı/yosunu almaz!)
            if (mat_id == 30u) {
                float rib = sin((v_tex_pos.x + v_tex_pos.z) * 18.0) * 0.5 + 0.5;
                tex_col *= (0.88 + 0.22 * rib * detail_near);
                bump_x = (rib - 0.5) * 0.22 * detail_near;
                bump_z = (n_fine - 0.5) * 0.12 * detail_near;
            } else {
                float dapple = (n_fine * 0.55 + n_micro * 0.45) - 0.5;
                tex_col *= (1.0 + dapple * 0.24 * detail_near + (n_macro - 0.5) * 0.16 * detail_mid);
                bump_x = (n_fine - 0.5) * 0.18 * detail_near;
                bump_z = (n_micro - 0.5) * 0.18 * detail_near;
            }
        } else {
            // Alp graniti, bazalt, yosunlu kaya (`MOSS_STONE=22`) ve kızıl kumtaşı (`RED_SANDSTONE=29`):
            if (mat_id == 4u) {
                tex_col = max(tex_col, vec3(0.22, 0.23, 0.26));
            }
            float basalt_col = sin(v_world_pos.x * 2.6 + v_world_pos.z * 2.1 + n_macro * 2.4) * 0.5 + 0.5;
            float strata = sin(v_world_pos.y * (is_red_sandstone ? 0.95 : 0.42) + n_alpine * 4.2) * 0.5 + 0.5;
            float crack = smoothstep(0.14, 0.015, abs(n_fine - 0.5));
            float pebble = (n_micro - 0.5) * 0.32;
            tex_col *= mix(1.0, 0.74 + 0.44 * mix(strata, n_ridge_crag, is_red_sandstone ? 0.30 : 0.55), 0.74 * detail_far);
            tex_col *= (1.0 - crack * 0.30 * detail_near + pebble * detail_near);
            if (tx_blend > 0.005) {
                float vein = hash21(vec2(floor(tx_cell.x * 0.5), tx_cell.y));
                vec3 rock_tx = tex_col * mix(0.82, 1.22, mix(tx_rnd, vein, 0.45));
                if (tx_rnd2 > 0.88) {
                    rock_tx *= 1.18;
                }
                tex_col = mix(tex_col, rock_tx, tx_blend);
            }
            if (!is_red_sandstone) {
                // Yüksek rakımlı (> 520 m) kayalık uçurumların çıkıntılarına ince kar tutunması
                float alpine_snow_dust = smoothstep(500.0, 820.0, v_world_pos.y)
                    * smoothstep(0.28, 0.72, n.y + (n_ridge_detail - 0.45) * 0.55);
                tex_col = mix(tex_col, vec3(0.90, 0.94, 0.99), alpine_snow_dust * 0.85 * detail_far);
                // Alçak rakımlı (< 440 m) uçurum çıkıntılarında ve MOSS_STONE üzerinde yosun tutunması
                float ledge_moss = smoothstep(0.35, 0.82, n.y) * smoothstep(0.45, 0.75, n_macro) * smoothstep(420.0, 90.0, v_world_pos.y);
                if (is_moss_stone) {
                    ledge_moss = max(ledge_moss, smoothstep(0.36, 0.72, n_macro) * 0.72);
                }
                tex_col = mix(tex_col, vec3(0.26, 0.39, 0.13), ledge_moss * 0.54);
                mat_spec = (1.0 - ledge_moss) * 0.14 * detail_near;
            }
            bump_x = (n_fine - 0.5) * 0.28 * detail_near + (n_ridge_crag - 0.5) * 0.38 * detail_far;
            bump_z = (basalt_col - 0.5) * 0.24 * detail_near + (n_ridge_detail - 0.5) * 0.36 * detail_far;
        }

        // Mikro-voksel kenar pahı (subtle edge bevel) + köşe derinliği (yalnızca voksel modunda)
        if (!is_smooth) {
            vec3 frac_v = fract(sample_p / sub_vox);
            vec3 edge_d = min(frac_v, 1.0 - frac_v);
            float min_edge = abs(n.y) > 0.5
                ? min(edge_d.x, edge_d.z)
                : (abs(n.x) > 0.5 ? min(edge_d.y, edge_d.z) : min(edge_d.x, edge_d.y));
            float bevel_fade = smoothstep(260.0, 14.0, dist);
            float crease = smoothstep(0.0, 0.065, min_edge);
            float rim_hi = smoothstep(0.055, 0.11, min_edge) * (1.0 - smoothstep(0.11, 0.18, min_edge));
            tex_col *= mix(0.92, 1.0, mix(1.0, crease, bevel_fade * 0.65));
            tex_col *= (1.0 + rim_hi * 0.03 * bevel_fade);
            // Kenar pahı boyunca normali eksen-uyumlu bükerek X/Y/Z yüzeylerde doğru ışık geçişi sağla
            vec2 edge_uv = abs(n.y) > 0.5 ? frac_v.xz : (abs(n.x) > 0.5 ? frac_v.yz : frac_v.xy);
            vec2 bevel_dir = (edge_uv - 0.5) * smoothstep(0.10, 0.0, min_edge) * bevel_fade * 0.09;
            bump_x += bevel_dir.x;
            bump_z += bevel_dir.y;
        }
    }

    // Dinamik hava durumu: kar örtüsü ve yağmur ıslaklığı (su altı ve yüksek göl tabanı hariç)
    bool cam_in_water_pre = (scene.planet_seed_params.w < -0.5);
    bool in_high_lake_bed = cam_in_water_pre && (cam_pos.y > 64.5) && (v_world_pos.y < cam_pos.y + 8.0);
    if (!is_water && !is_emissive && v_world_pos.y > 64.12 && !in_high_lake_bed) {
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
                float glint_s = vnoise3(v_world_pos * 30.0 + view_dir * 2.0);
                sparkle = max(sparkle, smoothstep(0.85, 0.96, glint_s) * detail_near * snow_mask * 0.85);
            }
            bump_x = mix(bump_x, (n_fine - 0.5) * 0.08 * detail_near, snow_mask);
            bump_z = mix(bump_z, (n_micro - 0.5) * 0.08 * detail_near, snow_mask);
        }
        float dyn_wet = scene.weather_params.z * (1.0 - snow_mask) * open_sky;
        if (dyn_wet > 0.01) {
            float puddle = smoothstep(0.45, 0.82, n.y) * smoothstep(0.42, 0.72, n_macro);
            float wet_mat_scale = (is_grass_mat || is_leaf_mat) ? 0.12 : ((is_dirt_mat || is_wood_mat) ? 0.25 : 0.72);
            tex_col *= mix(1.0, 0.84, dyn_wet * (0.45 + 0.35 * puddle));
            wet_spec = max(wet_spec, dyn_wet * wet_mat_scale * (0.30 + 0.45 * puddle));
            bump_x = mix(bump_x, 0.0, puddle * dyn_wet * 0.65);
            bump_z = mix(bump_z, 0.0, puddle * dyn_wet * 0.65);
            float rain_i = scene.weather_params.x;
            if (rain_i > 0.05 && dist < 35.0 && puddle > 0.15) {
                float r_fade = (1.0 - smoothstep(14.0, 35.0, dist)) * puddle * rain_i;
                vec2 rc = floor(v_world_pos.xz * 2.2);
                vec2 rp = fract(v_world_pos.xz * 2.2) - 0.5;
                float r_ph = fract(time * 1.65 + fract(sin(dot(rc, vec2(12.9898, 78.233))) * 43758.5453));
                float r_d = length(rp);
                float ring = sin((r_d - r_ph * 0.48) * 44.0) * exp(-abs(r_d - r_ph * 0.48) * 14.0) * (1.0 - r_ph);
                vec2 r_dir = rp / max(r_d, 0.001);
                bump_x += r_dir.x * ring * r_fade * 0.16;
                bump_z += r_dir.y * ring * r_fade * 0.16;
            }
        }
    }

    // Yüzey normaline eksen-hizalı teğet kabartma (dikey kayalıklarda gerçek 3B derinlik!)
    vec3 n_base = n;
    if (!is_smooth && !is_water && (is_grass_mat || is_sand_mat || is_snow_mat || is_dirt_mat) && abs(n.y) < 0.5) {
        float step_blend = smoothstep(18.0, 90.0, dist);
        n_base = normalize(mix(n, vec3(0.0, 1.0, 0.0), step_blend * 0.22));
    }
    vec3 bump_vec = abs(n_base.y) > 0.5
        ? vec3(bump_x, 0.0, bump_z)
        : (abs(n_base.x) > 0.5 ? vec3(0.0, bump_x, bump_z) : vec3(bump_x, bump_z, 0.0));
    vec3 n_lit = normalize(n_base + bump_vec);

    vec3 albedo_srgb = clamp(tex_col, 0.0, 1.0);
    if (scene.planet_seed_params.z > 0.5) {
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
        float v_sz_d = max(v_voxel_m, 0.125);
        ivec3 dbg_cell = ivec3(floor((v_world_pos - n * (v_sz_d * 0.12)) / v_sz_d));
        float dbg_rnd = hash31(dbg_cell);
        vec3 frac_d = fract((v_world_pos - n * (v_sz_d * 0.02)) / v_sz_d);
        vec3 ed = min(frac_d, 1.0 - frac_d);
        float min_ed = abs(n.y) > 0.5 ? min(ed.x, ed.z) : (abs(n.x) > 0.5 ? min(ed.y, ed.z) : min(ed.x, ed.y));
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

    float ndotl = max(dot(n_lit, light_dir), 0.0);
    // Gercek 2-kademeli donanim golge haritasi (5-tap/1-tap) + hareketli bulut golgesi (ndotl<=0.001 & !water iken atlanir)
    float csm_shadow = (ndotl > 0.001 || is_water)
        ? compute_csm_shadow(v_rel_pos, n, light_dir, ndotl, dist, is_water)
        : 0.0;
    float cloud_shadow = (scene.shadow_params.z > 0.5 && (ndotl > 0.001 || is_water))
        ? compute_cloud_shadow(v_world_pos, light_dir, time)
        : 1.0;
    float shadow = is_underside ? 0.0 : (csm_shadow * cloud_shadow);

    // Gunduz sicak altin gunes, gece gercekci karanlik gumus-mavi ay isigi (Purkinje etkisi!)
    vec3 sun_col = mix(vec3(1.00, 0.91, 0.74), vec3(1.00, 0.62, 0.30), sunset_t);
    vec3 moon_col = vec3(0.30, 0.46, 0.84);
    vec3 light_col = is_day ? sun_col : moon_col;
    float active_int = is_day
        ? sun_int * 0.80 * smoothstep(0.0, 0.14, sun_dir.y)
        : 0.135 * smoothstep(0.0, 0.18, -sun_dir.y);

    // Per-vertex Voxel AO temas gölgeleri (blok köşeleri, ağaç dipleri ve taş çevreleri)
    float ao_lin = pow(clamp(v_ao, 0.28, 1.0), 1.55);

    float hemi = n_lit.y * 0.5 + 0.5;
    vec3 sky_amb = mix(vec3(0.012, 0.022, 0.052), vec3(0.24, 0.36, 0.58) * 1.15, day_t);
    vec3 ground_amb = mix(vec3(0.005, 0.007, 0.014), vec3(0.14, 0.12, 0.085) * 1.25, day_t);
    vec3 ambient = mix(ground_amb, sky_amb, hemi) * mix(0.42, 0.68, day_t);
    float bounce = max(dot(n_lit, normalize(vec3(-light_dir.x, 0.32, -light_dir.z))), 0.0);
    ambient += light_col * bounce * (is_day ? 0.09 : 0.018);
    // Yeraltında (mağara/tünel içi) gökyüzü ortam ışığını ve aşırı parlamayı karart
    float cave_dark = smoothstep(2.0, 22.0, scene.planet_seed_params.w);
    ambient *= mix(1.0, mix(0.06, 0.35, shadow), cave_dark);
    active_int *= mix(1.0, 0.55, cave_dark * 0.75);

    // Yaprak/cimen icin yesil isik gecirgenligi (subsurface scattering - gunes ve ay isigi arkadan vurunca!)
    float sss_view = pow(max(dot(-view_dir, light_dir), 0.0), 2.8);
    vec3 sss_glow = is_foliage
        ? vec3(0.36, 0.98, 0.26) * sss_view * (is_day ? 0.52 : 0.28) * max(shadow, 0.20)
        : vec3(0.0);

    // Gece insan gozunun renk algisi (Purkinje): canli yesil/kirmizi gece serin mavi-griye doner
    float luma = dot(albedo, vec3(0.2126, 0.7152, 0.0722));
    vec3 night_albedo = mix(albedo, vec3(luma) * vec3(0.74, 0.86, 1.15), 0.62);
    vec3 eff_albedo = mix(night_albedo, albedo, day_t);
    if (is_underside) {
        eff_albedo = vec3(0.06, 0.055, 0.05) * (0.85 + 0.30 * n_med);
    }

    vec3 direct = light_col * active_int * (vec3(ndotl * shadow) + sss_glow);
    float lightning = scene.wind_params.w * smoothstep(0.35, 0.75, v_ao);
    vec3 lit = eff_albedo * (ambient * ao_lin + direct * mix(0.68, 1.0, ao_lin) + vec3(0.55, 0.72, 1.0) * lightning * (0.35 + 0.65 * max(n_lit.y, 0.15)));
    lit += light_col * sparkle * shadow * active_int * 0.40;
    if (mat_spec > 0.001) {
        vec3 half_m = normalize(light_dir + view_dir);
        float m_sp = pow(max(dot(n_lit, half_m), 0.0), 28.0) * mat_spec * active_int * shadow;
        lit += light_col * m_sp * 0.28;
    }
    if (wet_spec > 0.001) {
        float wet_overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);
        vec3 half_w = normalize(light_dir + view_dir);
        float w_sp = pow(max(dot(n_lit, half_w), 0.0), 56.0) * wet_spec * active_int * shadow;
        float w_fr = pow(1.0 - max(dot(n_lit, view_dir), 0.0), 4.0) * wet_spec * 0.11 * (1.0 - wet_overcast * 0.55);
        lit += light_col * w_sp * 0.55 + sky_gradient(reflect(-view_dir, n_lit), light_dir) * w_fr * mix(0.12, 0.72, day_t);
    }

    bool cam_in_water = (scene.planet_seed_params.w < -0.5);
    float sub_t = cam_in_water
        ? ((cam_pos.y <= 64.5) ? smoothstep(64.25, 63.35, cam_pos.y) : 1.0)
        : 0.0;

    float out_alpha = 1.0;
    if (is_emissive) {
        // Sıcak (CAMPFIRE_EMBER=24) vs soğuk buz çekirdeği (ICE_CORE=31) vs kristal (CRYSTAL=8) ayrımı!
        // HDR lineer parlaklık: 1.6..3.8 arası -> post_process.frag Bloom (>1.05) tetikler!
        bool is_warm_ember = (mat_id == 24u) || (mat_id != 8u && mat_id != 31u && v_color.r > v_color.b * 1.35);
        bool is_cold_ice = (mat_id == 31u);
        float pulse_t = is_warm_ember
            ? (0.90 + 0.22 * sin(time * 7.5 + v_world_pos.x * 3.1 + v_world_pos.z * 2.7)
               + 0.10 * sin(time * 17.3 + v_world_pos.y * 5.2))
            : (0.92 + 0.14 * sin(time * 2.2 + v_world_pos.x * 1.4 + v_world_pos.y * 1.9 + v_world_pos.z * 1.1));
        float fres_e = pow(1.0 - max(dot(n, view_dir), 0.0), 2.2);
        float facet_e = 0.78 + 0.44 * (do_detail_noise ? vnoise3(v_tex_pos * 4.5) : noise2(v_tex_pos.xz * 4.5));
        vec3 core_tint = is_warm_ember
            ? mix(albedo, vec3(1.0, 0.72, 0.24), 0.48)
            : (is_cold_ice ? mix(albedo, vec3(0.76, 0.95, 1.0), 0.42) : mix(albedo, vec3(0.95, 0.92, 0.80), 0.36));
        lit = mix(albedo, core_tint, facet_e * 0.65) * (2.35 + 1.35 * fres_e) * pulse_t;
    } else if (is_water) {
        // Çok katmanlı rüzgarlı dalgalar, kıyı/dalga köpüğü, senkron bulut yansıması ve Fresnel!
        vec2 wp = v_world_pos.xz;
        vec2 wind_v = scene.wind_params.xy;
        float wind_spd = length(wind_v);
        vec2 wind_dir = (wind_spd > 0.05) ? (wind_v / wind_spd) : vec2(0.92, 0.39);
        vec2 wind_perp = vec2(-wind_dir.y, wind_dir.x);
        float wave_amp = clamp(0.78 + wind_spd * 0.14, 0.78, 2.15);
        vec2 w_drift = wind_dir * (time * (0.65 + wind_spd * 0.28));
        float wu = dot(wp - w_drift, wind_dir);
        float wv = dot(wp - w_drift, wind_perp);
        float w1 = sin(wu * 1.85 + wv * 0.45 + time * 1.15) * 0.024 * wave_amp;
        float w2 = cos(wv * 2.45 - wu * 0.55 - time * 0.95) * 0.020 * wave_amp;
        float w3 = sin((wu - wv) * 3.8 + time * 2.1) * 0.012 * wave_amp;
        float w4 = cos((wu + wv) * 5.2 - time * 1.8) * 0.009 * wave_amp;
        float w5 = (noise2(wp * 3.8 - w_drift * 0.9) - 0.5) * 0.016 * detail_near * wave_amp;
        float rain_i = scene.weather_params.x;
        vec2 ripple_grad = vec2(0.0);
        float ripple_foam = 0.0;
        if (rain_i > 0.02 && dist < 85.0) {
            float fade_r = 1.0 - smoothstep(35.0, 85.0, dist);
            for (int ri = 0; ri < 2; ri++) {
                float sc = (ri == 0) ? 1.85 : 3.2;
                vec2 rp = wp * sc + vec2(float(ri) * 13.7, float(ri) * 7.3);
                vec2 cell = floor(rp);
                vec2 f = fract(rp) - 0.5;
                float rnd = hash21(cell);
                float t_drop = fract(time * (1.6 + rnd * 0.9) + rnd * 6.28);
                vec2 center = (vec2(hash21(cell + 19.3), hash21(cell + 47.1)) - 0.5) * 0.55;
                vec2 d = f - center;
                float r_len = length(d);
                float ring = sin((r_len - t_drop * 0.45) * 42.0) * exp(-r_len * 7.0) * (1.0 - t_drop);
                vec2 dir2 = r_len > 0.001 ? (d / r_len) : vec2(0.0);
                ripple_grad += dir2 * ring * 0.095 * rain_i * fade_r;
                ripple_foam += max(ring, 0.0) * rain_i * fade_r * 0.18;
            }
        }
        vec2 w_grad = wind_dir * (w1 + w3) + wind_perp * (w2 + w4) + vec2(w5, -w5) + ripple_grad;
        vec3 wn = normalize(vec3(w_grad.x, 1.0, w_grad.y));

        float ndotv = max(dot(wn, view_dir), 0.0);
        float fresnel = pow(1.0 - ndotv, 4.2);
        vec3 refl_dir = reflect(-view_dir, wn);
        vec3 refl_col = sky_gradient(refl_dir, light_dir) * mix(0.65, 0.94, day_t);

        // Gökyüzündeki bulut katmanı (volumetric_clouds.frag) ile birebir hız/ölçek/kapalılıkta su yansıması
        if (refl_dir.y > 0.02) {
            float t_rc = max(2100.0 - v_world_pos.y, 200.0) / max(refl_dir.y, 0.06);
            vec2 r_xz = v_world_pos.xz + refl_dir.xz * t_rc + vec2(time * 28.0, time * 13.0);
            vec2 rw = vec2(
                noise2(r_xz * 0.00068 + vec2(5.2, -3.7)) - 0.5,
                noise2(r_xz * 0.00068 + vec2(-8.1, 6.4)) - 0.5
            ) * 310.0;
            vec2 rp_c = r_xz + rw;
            float r_macro = noise2(rp_c * 0.00088) * 0.60
                          + noise2(rp_c * 0.00210 + vec2(17.3, -9.1)) * 0.28
                          + noise2(rp_c * 0.00480 + vec2(-5.4, 23.7)) * 0.12;
            float r_overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);
            float r_th = 0.41 - r_overcast * 0.23;
            float r_cl = smoothstep(r_th, r_th + 0.20, r_macro) * smoothstep(0.02, 0.14, refl_dir.y);
            vec3 r_cl_col = mix(vec3(0.03, 0.04, 0.09), mix(vec3(0.95, 0.88, 0.78), vec3(1.0, 0.62, 0.36), sunset_t), day_t);
            r_cl_col = mix(r_cl_col, vec3(0.32, 0.36, 0.44) * mix(0.12, 1.0, day_t), r_overcast * 0.60)
                     + vec3(0.55, 0.72, 1.0) * scene.wind_params.w * 0.55;
            refl_col = mix(refl_col, r_cl_col, r_cl * mix(0.48, 0.78, r_overcast));
        }

        vec3 half_v = normalize(light_dir + view_dir);
        float spec_tight = pow(max(dot(wn, half_v), 0.0), 320.0) * active_int * shadow;
        float spec_broad = pow(max(dot(wn, half_v), 0.0), 36.0) * active_int * shadow * 0.16;

        // Kıyıya yakınlık: üçgenleşmiş v_ao bandını kıyı gürültüsü + LOD daraltmasıyla organik şeride çevir
        float ao_raw = clamp((0.96 - v_ao) * 2.9, 0.0, 1.0);
        float coast_n = noise2(wp * 0.52) * 0.62 + noise2(wp * 1.85) * 0.38;
        float shore_vox = smoothstep(0.18, 0.88, ao_raw + (coast_n - 0.48) * 0.58 * smoothstep(0.0, 0.25, ao_raw));
        float lod_tight = smoothstep(1.0, 8.0, v_voxel_m);
        float shore = is_smooth ? 0.0 : mix(shore_vox, pow(shore_vox, 2.6), lod_tight);
        float shoal_var = is_smooth ? (noise2(wp * 0.015) * 0.28) : 0.0;

        float high_lake_t = smoothstep(66.0, 82.0, v_world_pos.y);
        vec3 shallow_col = mix(vec3(0.008, 0.034, 0.058), vec3(0.028, 0.29, 0.35), day_t);
        vec3 deep_col = mix(vec3(0.004, 0.014, 0.034), vec3(0.010, 0.092, 0.160), day_t);
        deep_col = mix(deep_col, shallow_col * 0.72, high_lake_t * 0.65);
        vec3 water_body = mix(deep_col, shallow_col, clamp(shore + shoal_var, 0.0, 1.0)) * (0.44 + 0.56 * shadow);
        // Sığ suda ve berrak yüksek dağ göllerinde yüzeyden görünen kostik ağı
        float caust_vis = mix(shore, max(shore, 0.45), high_lake_t);
        if (caust_vis > 0.05 && dist < 120.0) {
            float sc_a = sin(wp.x * 2.7 + time * 1.9 + sin(wp.y * 2.3 - time * 1.4));
            float sc_b = cos(wp.y * 2.9 - time * 1.6 + cos(wp.x * 2.1 + time * 1.7));
            float s_caust = pow(clamp((sc_a * sc_b) * 0.5 + 0.5, 0.0, 1.0), 4.5);
            water_body += light_col * s_caust * caust_vis * shadow * active_int * 0.26 * (1.0 - smoothstep(45.0, 120.0, dist));
        }

        // Kıyıda dantelli beyaz köpük + şiddetli rüzgarda beyaz dalga tepeleri (whitecaps)
        float foam_wave = sin(wu * 2.8 + wv * 1.4 - time * 2.8) * 0.5 + 0.5;
        float foam_noise = noise2(wp * 4.5 - w_drift * 0.35);
        float foam_lace = noise2(wp * 13.5 - w_drift * 0.65);
        float foam_mask = smoothstep(0.32, 0.74, shore + (foam_wave * 0.26 + foam_noise * 0.24 + foam_lace * 0.14 - 0.16)) * shore;
        float wind_gust = smoothstep(4.2, 8.8, wind_spd);
        float crest = smoothstep(
            0.68,
            0.90,
            noise2(wp * 0.85 - w_drift * 0.75) * 0.6 + noise2(wp * 2.4 - w_drift * 1.1) * 0.4
        );
        float whitecap = crest * wind_gust * (1.0 - smoothstep(120.0, 320.0, dist)) * 0.65;
        foam_mask = clamp(foam_mask + ripple_foam + whitecap, 0.0, 1.0);
        vec3 foam_col = mix(vec3(0.14, 0.18, 0.28), vec3(0.96, 0.98, 1.00), day_t) * (0.52 + 0.48 * shadow);

        vec3 surf_lit = mix(water_body, refl_col, clamp(0.15 + fresnel * 0.82, 0.0, 0.93));
        surf_lit += light_col * (spec_tight * 2.1 + spec_broad);
        surf_lit = mix(surf_lit, foam_col, foam_mask * 0.78);
        float surf_alpha = clamp(mix(0.54, 0.95, fresnel) + foam_mask * 0.32, 0.52, 0.98);

        float water_surf_y = v_world_pos.y;
        float sub_t_water = cam_in_water
            ? ((cam_pos.y <= 64.5)
                ? smoothstep(64.25, 63.35, cam_pos.y)
                : smoothstep(water_surf_y + 0.25, water_surf_y - 0.15, cam_pos.y))
            : 0.0;
        sub_t = sub_t_water;
        if (sub_t_water > 0.001) {
            // Su altından yukarı bakış: yumuşak Snell Penceresi (yerel su yüzeyi yüksekliğiyle uyumlu!)
            float up_cos = max(dot(-wn, view_dir), 0.0);
            float snell_win = smoothstep(0.38, 0.66, up_cos);
            vec3 tir_col = mix(vec3(0.003, 0.010, 0.022), vec3(0.010, 0.055, 0.095), day_t);
            vec3 sky_up = sky_gradient(-view_dir + wn * 0.14, light_dir) * mix(0.45, 0.68, day_t) * vec3(0.65, 0.88, 0.96);
            vec3 snell_lit = mix(tir_col, sky_up, snell_win);
            float snell_alpha = mix(0.76, 0.22, snell_win);
            lit = mix(surf_lit, snell_lit, sub_t_water);
            out_alpha = mix(surf_alpha, snell_alpha, sub_t_water);
        } else {
            lit = surf_lit;
            out_alpha = surf_alpha;
        }
    } else {
        bool in_sea_under = (v_world_pos.y < 64.0)
            && (cam_in_water || (scene.planet_seed_params.w < 0.5 && !is_underside && v_ao > 0.48));
        bool in_lake_under = cam_in_water
            && (cam_pos.y > 64.5)
            && (v_world_pos.y <= cam_pos.y + 10.0)
            && !is_underside;
        if (in_sea_under || in_lake_under) {
            // Su altındaki araziye güneş yönüyle hizalı kromatik kostik ağı + renk soğurması (deniz & yüksek göller!)
            float water_ref_y = (cam_pos.y > 64.5 && cam_in_water) ? (cam_pos.y + 1.5) : 64.0;
            float depth_under = max(water_ref_y - v_world_pos.y, 0.35);
            float lake_fade = in_lake_under ? smoothstep(cam_pos.y + 10.0, cam_pos.y + 2.0, v_world_pos.y) : 1.0;
            float d_frac = clamp(depth_under / 45.0, 0.0, 1.0);
            vec2 cp = v_world_pos.xz + light_dir.xz * (depth_under / max(light_dir.y, 0.22));
            float c1 = sin(cp.x * 1.9 + time * 1.7 + sin(cp.y * 1.6 - time * 1.2));
            float c2 = cos(cp.y * 2.1 - time * 1.4 + cos(cp.x * 1.5 + time * 1.5));
            float c3 = sin((cp.x - cp.y) * 2.8 + time * 2.1);
            float c4 = cos((cp.x + cp.y) * 3.4 - time * 1.9);
            float caustic_r = pow(clamp((c1 * c2) * 0.5 + 0.5, 0.0, 1.0), 3.8);
            float caustic_g = pow(clamp((c2 * c3) * 0.5 + 0.5, 0.0, 1.0), 4.2);
            float caustic_b = pow(clamp((c3 * c4) * 0.5 + 0.5, 0.0, 1.0), 4.6);
            vec3 caustic_col = light_col * vec3(caustic_r * 1.05, caustic_g * 0.98, caustic_b * 0.95 + caustic_g * 0.25);
            lit += caustic_col * shadow * active_int * exp(-depth_under * 0.040) * 0.68 * lake_fade;
            vec3 absorb = exp(-depth_under * vec3(0.032, 0.011, 0.006));
            lit *= mix(vec3(1.0), absorb, 0.68 * lake_fade);
            vec3 uw_tint = mix(vec3(0.003, 0.010, 0.022), vec3(0.010, 0.055, 0.088), day_t);
            lit = mix(lit, uw_tint, d_frac * 0.36 * lake_fade);
        }
    }

    // Kamera su altına girerken yumuşak geçiş (cam_depth < -0.5 ile kuru yeraltı mağaraları korunur)
    if (sub_t > 0.001) {
        float cam_depth = (cam_pos.y <= 64.5) ? clamp((64.0 - cam_pos.y) / 45.0, 0.0, 1.0) : 0.20;
        vec3 shallow_fog = mix(vec3(0.003, 0.009, 0.022), vec3(0.009, 0.052, 0.082), day_t);
        vec3 deep_fog = mix(vec3(0.001, 0.004, 0.012), vec3(0.003, 0.020, 0.045), day_t);
        vec3 uw_col = mix(shallow_fog, deep_fog, cam_depth);
        float uw_sun = pow(max(dot(-view_dir, light_dir), 0.0), 4.0) * (is_day ? 1.0 : 0.18);
        uw_col += vec3(0.04, 0.14, 0.18) * uw_sun * (1.0 - cam_depth * 0.65) * 0.45;
        vec3 transmittance_uw = exp(-dist * vec3(0.028, 0.012, 0.008));
        vec3 uw_lit = lit * transmittance_uw + uw_col * (vec3(1.0) - transmittance_uw);
        lit = mix(lit, uw_lit, sub_t);
    }

    // Adaptive Atmospheric Fog + Sabah/Akşam Vadi Sisi & Rayleigh/Mie Güneş In-Scattering (HDR lineer uzay):
    // 1. Genel yükseklik sisi + sabah/akşam alçak vadilere (64..260 m) çöken nemli vadi sisi katmanı
    // 2. Gökyüzü (`sky_hud.frag`) ile %100 uyumlu Rayleigh + Mie saçılımı & sıcak güneş in-scattering
    // 3. Gölge-duyarlı güneş saçılımı + HDR lineer çıkış (ACES/Gamma/Bloom `post_process.frag`'de!)
    float fog_dist = max(dist - 32.0, 0.0);
    float base_sigma = scene.fog_color_density.w;

    const float H_FALLOFF = 0.0018;
    float cam_h = max(cam_pos.y - 64.0, 0.0);
    float dy = v_world_pos.y - cam_pos.y;
    float b_dy = H_FALLOFF * dy;
    float height_integral = (abs(b_dy) > 0.001)
        ? (1.0 - exp(-b_dy)) / b_dy
        : 1.0 - 0.5 * b_dy;
    float valley_optical = fog_dist * (base_sigma * 0.42) * exp(-H_FALLOFF * cam_h) * clamp(height_integral, 0.0, 2.4);

    // Sabah / akşam nemli vadi sisi (alçak vadilerde yoğunlaşan organik pus katmanı)
    float twilight_mist = smoothstep(-0.14, 0.06, sun_dir.y) * (1.0 - smoothstep(0.16, 0.44, sun_dir.y));
    float mist_boost = 1.0 + twilight_mist * 1.45 + scene.weather_params.x * 0.65;
    const float MIST_H_FALLOFF = 0.0068;
    float mist_b_dy = MIST_H_FALLOFF * dy;
    float mist_integral = (abs(mist_b_dy) > 0.001)
        ? (1.0 - exp(-mist_b_dy)) / mist_b_dy
        : 1.0 - 0.5 * mist_b_dy;
    float mist_wisp = 0.82 + 0.36 * noise2(v_world_pos.xz * 0.0028 + vec2(time * 0.015, -time * 0.009));
    float valley_mist_opt = max(dist - 42.0, 0.0)
        * (min(base_sigma, 0.00036) * 0.72 * mist_boost * mist_wisp)
        * exp(-MIST_H_FALLOFF * cam_h) * clamp(mist_integral, 0.0, 2.2);

    float strato_thin = exp(-max(cam_pos.y - 1400.0, 0.0) / 7500.0);
    float aerial_optical = max(dist - 180.0, 0.0) * (base_sigma * 0.38) * strato_thin;
    float total_optical = valley_optical + valley_mist_opt + aerial_optical;
    float base_hor_end = 2.25 / max(base_sigma, 0.00010);
    float high_alt_hor = smoothstep(900.0, 2600.0, cam_pos.y);
    float hor_end = mix(base_hor_end, max(base_hor_end, 24000.0), high_alt_hor);
    float hor_fade = smoothstep(hor_end * 0.68, hor_end * 0.95, dist);
    float fog_t = max(1.0 - exp(-total_optical), hor_fade);

    // sky_hud.frag ile uyumlu Rayleigh + Mie atmosfer gökyüzü ve güneş in-scattering
    vec3 rd_sky = -view_dir;
    float space_t = smoothstep(8000.0, 55000.0, cam_pos.y);
    float atmo_vis = 1.0 - space_t;
    vec3 fog_lin = clamp(scene.fog_color_density.xyz, 0.0, 1.0);
    float sdot_sky_raw = dot(rd_sky, sun_dir);
    float sdot_sky = max(sdot_sky_raw, 0.0);
    float up_sky = clamp(rd_sky.y, 0.0, 1.0);

    const vec3 tau_R = vec3(0.055, 0.130, 0.310);
    const float tau_M = 0.042;
    const float g_mie = 0.76;
    float air_view = 1.0 / (up_sky + 0.068);
    float air_sun = 1.0 / (max(sun_dir.y, 0.0) + 0.068);
    vec3 sun_trans = exp(-(tau_R + vec3(tau_M)) * air_sun);
    vec3 view_trans = exp(-(tau_R + vec3(tau_M)) * air_view);
    float ray_phase = 0.75 * (1.0 + sdot_sky_raw * sdot_sky_raw);
    float hg_mie = (1.0 - g_mie * g_mie) / (4.0 * 3.14159265 * pow(max(1.0 + g_mie * g_mie - 2.0 * g_mie * sdot_sky_raw, 0.01), 1.5));

    vec3 golden_hor_sky = mix(vec3(1.00, 0.50, 0.22), vec3(0.62, 0.36, 0.52), smoothstep(0.35, -0.45, sdot_sky_raw));
    vec3 sky_hor = mix(fog_lin * atmo_vis, mix(fog_lin * atmo_vis, golden_hor_sky * atmo_vis, 0.62), sunset_t * atmo_vis);
    vec3 sky_zen = mix(
        vec3(0.0018, 0.0038, 0.011),
        mix(vec3(0.13, 0.33, 0.74), vec3(0.14, 0.22, 0.54), sunset_t),
        day_t * atmo_vis
    );
    vec3 sky_exact = mix(sky_hor, sky_zen, pow(up_sky, 0.50));
    vec3 ray_sky = vec3(0.18, 0.42, 0.88) * (1.0 - view_trans) * ray_phase * (0.45 + 0.55 * sun_trans) * atmo_vis;
    sky_exact = mix(sky_exact, max(sky_exact, ray_sky), day_t * 0.50);
    float hor_band_sky = pow(1.0 - up_sky, 5.0) * atmo_vis;
    vec3 mie_band_sky = mix(vec3(0.45, 0.68, 0.96), vec3(1.0, 0.56, 0.26), sunset_t);
    sky_exact += mie_band_sky * hor_band_sky * (0.14 + 0.38 * pow(sdot_sky, 2.2)) * day_t;
    if (rd_sky.y < 0.0) {
        vec3 ground_fog = mix(vec3(0.0018, 0.0035, 0.009), vec3(0.18, 0.21, 0.29), day_t * atmo_vis);
        sky_exact = mix(sky_hor * 0.90, ground_fog, clamp(-rd_sky.y * 2.5, 0.0, 1.0));
    }
    float precip_overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0) * atmo_vis;
    if (precip_overcast > 0.01) {
        vec3 storm_sky = mix(vec3(0.022, 0.028, 0.042), vec3(0.26, 0.29, 0.34), day_t);
        sky_exact = mix(sky_exact, storm_sky, precip_overcast * 0.68);
    }
    if (scene.wind_params.w > 0.001) {
        sky_exact += vec3(0.55, 0.72, 1.0) * scene.wind_params.w * 0.75 * atmo_vis;
    }
    float hor_dip_sky = -sqrt(2.0 * max(cam_pos.y - 64.0, 0.0) / 1737400.0);
    float sky_sun_vis = max(smoothstep(-0.08, 0.04, sun_dir.y) * smoothstep(hor_dip_sky - 0.02, hor_dip_sky + 0.02, rd_sky.y), space_t);
    if (sky_sun_vis > 0.001) {
        float halo_att = mix(1.0, 0.20, precip_overcast);
        vec3 sun_halo = mix(vec3(1.0, 0.76, 0.46), vec3(1.0, 0.46, 0.20), sunset_t);
        sky_exact += sun_halo * (pow(sdot_sky, 5.5) * 0.42 + clamp(hg_mie * 0.14, 0.0, 1.1)) * mix(0.50, 0.05, space_t) * sky_sun_vis * halo_att;
    }

    float sun_lit_gate = clamp(shadow * smoothstep(-0.02, 0.28, ndotl), 0.0, 1.0);
    float air_scatter_gate = mix(0.25, 1.0, sun_lit_gate);
    float mie_forward = clamp(pow(max(dot(rd_sky, light_dir), 0.0), 5.0) * 0.65 + hg_mie * 0.16, 0.0, 1.0);
    float sun_scatter = mie_forward * air_scatter_gate;

    vec3 alpine_cool = mix(vec3(0.008, 0.015, 0.036), vec3(0.56, 0.68, 0.84), day_t);
    vec3 mist_sun_tint = mix(vec3(0.68, 0.76, 0.88), vec3(1.00, 0.76, 0.56), twilight_mist * smoothstep(-0.3, 0.8, sdot_sky_raw));
    vec3 valley_mist_col = mix(vec3(0.010, 0.018, 0.040), mist_sun_tint, day_t);
    vec3 scatter_col = is_day
        ? mix(vec3(1.00, 0.84, 0.60), vec3(1.06, 0.54, 0.22), sunset_t) * mix(0.55, 1.15, clamp(sun_trans.r * 1.4, 0.0, 1.0))
        : vec3(0.14, 0.22, 0.44);
    float valley_ratio = clamp((valley_optical + valley_mist_opt) / max(total_optical, 0.0001), 0.0, 1.0);
    vec3 base_fog_col = mix(mix(fog_lin, alpine_cool, 0.34), valley_mist_col, valley_ratio * (0.38 + 0.24 * twilight_mist));
    if (precip_overcast > 0.01) {
        vec3 storm_fog_col = mix(vec3(0.022, 0.028, 0.042), vec3(0.26, 0.29, 0.34), day_t);
        base_fog_col = mix(base_fog_col, storm_fog_col, precip_overcast * 0.55);
    }
    if (scene.wind_params.w > 0.001) {
        base_fog_col += vec3(0.42, 0.58, 0.88) * scene.wind_params.w * 0.55 * atmo_vis;
    }
    vec3 fog_col = mix(
        base_fog_col,
        scatter_col,
        sun_scatter * (is_day ? 0.34 : 0.14) * (1.0 - precip_overcast * 0.80)
    );
    float far_sky_blend = smoothstep(hor_end * 0.38, hor_end * 0.90, dist);
    fog_col = mix(fog_col, sky_exact, max(hor_fade, far_sky_blend));
    vec3 col = mix(lit, fog_col, clamp(fog_t, 0.0, 1.0));

    // Doğrudan lineer HDR çıkışı (`post_process.frag` Bloom + Auto-Exposure + ACES + Gamma + FXAA uygular!)
    out_color = vec4(max(col, vec3(0.0)), out_alpha);
}
