#version 460

layout(location = 0) in vec2 v_uv;

layout(std140, set = 0, binding = 0) uniform SceneUBO {
    mat4 view_proj;
    mat4 inv_view_proj;
    mat4 light_vp[2];
    vec4 cam_pos_time;      // xyz: cam_pos, w: time
    vec4 sun_dir_intensity; // xyz: sun_dir, w: intensity
    vec4 fog_color_density; // xyz: horizon fog rgb, w: fog density
    vec4 screen_hud_params; // x: w, y: h, z: hud, w: wireframe
    vec4 shadow_params;     // x: c0_dist, y: c1_dist, z: shadow_on, w: 1/res
    vec4 planet_seed_params;
    vec4 brush_sphere;
    vec4 weather_params;
    vec4 wind_params;
} scene;

layout(set = 0, binding = 2) uniform sampler2DArrayShadow shadow_map;
layout(set = 0, binding = 3) uniform sampler2D depth_tex;

layout(push_constant) uniform CloudPush {
    vec4 params; // x: cloud_mode (0=off, 1=kumulus med, 2=kumulus ult, 3=voksel 3b), y: cloud_min_y, z: cloud_max_y, w: coverage
    uvec4 pad;
} pc;

layout(location = 0) out vec4 out_color;

float interleaved_gradient_noise(vec2 p) {
    return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
}

float hash21(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

float hash31(vec3 p) {
    p = fract(p * 0.1031);
    p += dot(p, p.yzx + 33.33);
    return fract((p.x + p.y) * p.z);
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

float noise3(vec3 p) {
    vec3 i = floor(p);
    vec3 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    float n000 = hash31(i + vec3(0.0, 0.0, 0.0));
    float n100 = hash31(i + vec3(1.0, 0.0, 0.0));
    float n010 = hash31(i + vec3(0.0, 1.0, 0.0));
    float n110 = hash31(i + vec3(1.0, 1.0, 0.0));
    float n001 = hash31(i + vec3(0.0, 0.0, 1.0));
    float n101 = hash31(i + vec3(1.0, 0.0, 1.0));
    float n011 = hash31(i + vec3(0.0, 1.0, 1.0));
    float n111 = hash31(i + vec3(1.0, 1.0, 1.0));
    float x00 = mix(n000, n100, f.x);
    float x10 = mix(n010, n110, f.x);
    float x01 = mix(n001, n101, f.x);
    float x11 = mix(n011, n111, f.x);
    return mix(mix(x00, x10, f.y), mix(x01, x11, f.y), f.z);
}

// Parçalı prosedürel kümülüs bulutları (400-1200 m ölçek — voxel_mesh.frag & flora.frag ile %100 senkron!)
float cloud_macro_2d(vec2 xz) {
    vec2 w = vec2(
        noise2(xz * 0.00068 + vec2(5.2, -3.7)) - 0.5,
        noise2(xz * 0.00068 + vec2(-8.1, 6.4)) - 0.5
    ) * 310.0;
    vec2 p = xz + w;
    float n0 = noise2(p * 0.00088);
    float n1 = noise2(p * 0.00210 + vec2(17.3, -9.1));
    float n2 = noise2(p * 0.00480 + vec2(-5.4, 23.7));
    return n0 * 0.60 + n1 * 0.28 + n2 * 0.12;
}

// Sıkı, kabartmalı, tok pamuksu 3B prosedürel kümülüs & fırtına örsü (Seçenek B)
float sample_cloud_density(vec3 pos, float min_y, float max_y, float time, float coverage, float overcast) {
    if (pos.y <= min_y || pos.y >= max_y) {
        return 0.0;
    }

    vec3 wind = vec3(time * 28.0, 0.0, time * 13.0);
    vec3 pw = pos + wind;

    float macro = cloud_macro_2d(pw.xz);
    float threshold = 1.0 - coverage * 0.90;
    float island = smoothstep(threshold - 0.02, threshold + 0.14, macro);
    if (island < 0.005) {
        return 0.0;
    }

    // Her bulut adasına rastgele taban yüksekliği ve 335..520m kabuğu içinde kalın kubbe
    float alt_rnd = noise2(pw.xz * 0.00065 + vec2(41.2, -19.7));
    float thick_rnd = noise2(pw.xz * 0.00095 - vec2(12.5, 31.4));
    float span_y = max(max_y - min_y, 100.0);
    float local_min_y = mix(min_y, min_y + span_y * 0.24, alt_rnd) * (1.0 - overcast * 0.06);
    float storm_boost = mix(1.0, 1.28, overcast * smoothstep(0.45, 0.90, island));
    float local_thick = mix(span_y * 0.45, span_y * 0.96, thick_rnd * (0.40 + 0.60 * island)) * storm_boost;
    float local_max_y = min(local_min_y + local_thick, max_y);

    float h = (pos.y - local_min_y) / max(local_max_y - local_min_y, 1.0);
    if (h <= 0.001 || h >= 0.999) {
        return 0.0;
    }

    // Düz tabanlı, yukarıda sıkı kubbeli karnabahar kümülüs + fırtına örsü
    float top_h = mix(0.56, 1.0, island);
    float bottom_flat = smoothstep(0.0, 0.12, h);
    float dome_top = 1.0 - smoothstep(top_h * 0.48, top_h, h);
    float anvil_band = smoothstep(0.64, 0.86, h) * (1.0 - smoothstep(0.90, 1.0, h));
    float anvil_strength = (overcast * 0.42 + smoothstep(0.68, 0.95, island) * 0.18) * anvil_band;
    float vertical_mask = clamp(bottom_flat * dome_top + anvil_strength, 0.0, 1.0);
    if (vertical_mask < 0.005) {
        return 0.0;
    }

    // Çok ölçekli sıkı pamuksu kabartı (200 m lob + 75 m kümeler + 30 m kenar kıvrımı)
    vec3 evo0 = vec3(0.0, time * 0.042, time * 0.018);
    vec3 evo1 = vec3(-time * 0.028, time * 0.065, 0.0);
    float p0 = noise3(pw * vec3(0.0044, 0.0062, 0.0044) + evo0);
    float p1 = noise3(pw * vec3(0.0115, 0.0150, 0.0115) + vec3(11.7, -4.3, 8.2) + evo1);
    float p2 = noise3(pw * vec3(0.0270, 0.0320, 0.0270) + vec3(-6.1, 14.9, -3.4));
    float b0 = pow(clamp(1.0 - abs(p0 * 2.0 - 1.0), 0.0, 1.0), 0.85);
    float b1 = (1.0 - abs(p1 * 2.0 - 1.0)) * 0.34;
    float b2 = (1.0 - abs(p2 * 2.0 - 1.0)) * 0.14;

    float shape = vertical_mask * mix(island, max(island, 0.56), anvil_strength)
        + (b0 - 0.48) * 0.26
        + (b1 - 0.16)
        + (b2 - 0.06);
    // Keskin, tok kenar: gaz/sis halesi yerine net pamuklu siluet
    return smoothstep(0.28, 0.45, shape);
}

// Kübik 3B voksel bulut doluluğu (Seçenek A — 12 m küplerle çok katmanlı 3B kümülüs)
bool sample_cloud_voxel(
    ivec3 cell,
    float vox_m,
    vec2 cam_xz_wind,
    float planet_r,
    float min_y,
    float max_y,
    float coverage,
    float overcast,
    out float out_h_frac
) {
    out_h_frac = 0.0;
    vec3 pw = (vec3(cell) + 0.5) * vox_m;
    vec2 d_xz = pw.xz - cam_xz_wind;
    float sph_y = pw.y + dot(d_xz, d_xz) / (2.0 * planet_r);
    if (sph_y <= min_y || sph_y >= max_y) {
        return false;
    }

    float macro = cloud_macro_2d(pw.xz);
    float threshold = 1.0 - coverage * 0.90;
    float island = smoothstep(threshold - 0.02, threshold + 0.14, macro);
    if (island < 0.08) {
        return false;
    }

    float alt_rnd = noise2(pw.xz * 0.00065 + vec2(41.2, -19.7));
    float thick_rnd = noise2(pw.xz * 0.00095 - vec2(12.5, 31.4));
    float span_y = max(max_y - min_y, 100.0);
    float local_min_y = mix(min_y, min_y + span_y * 0.22, alt_rnd) * (1.0 - overcast * 0.06);
    float storm_boost = mix(1.0, 1.25, overcast * smoothstep(0.45, 0.90, island));
    float local_thick = mix(42.0, span_y * 0.94, thick_rnd * (0.45 + 0.55 * island)) * storm_boost;
    float local_max_y = min(local_min_y + local_thick, max_y);

    float h = (sph_y - local_min_y) / max(local_max_y - local_min_y, 1.0);
    if (h <= 0.0 || h >= 1.0) {
        return false;
    }

    float top_h = mix(0.55, 1.0, island);
    float bottom_flat = smoothstep(0.0, 0.10, h);
    float dome_top = 1.0 - smoothstep(top_h * 0.45, top_h, h);
    float vertical_mask = bottom_flat * dome_top;
    if (vertical_mask < 0.08) {
        return false;
    }

    float p0 = noise3(vec3(pw.x, sph_y, pw.z) * vec3(0.0046, 0.0068, 0.0046));
    float billow = 1.0 - abs(p0 * 2.0 - 1.0);
    float shape = vertical_mask * island + (billow - 0.46) * 0.24;
    out_h_frac = clamp((sph_y - min_y) / span_y, 0.0, 1.0);
    return shape > 0.34;
}

// Orta İrtifa 3B Altokümülüs / Örs Katmanı (5,200..6,500 m — zamanla evrilen jet-stream üst tabakası)
float sample_mid_cloud_density(vec3 pos, float min_y, float max_y, float time) {
    if (pos.y <= min_y || pos.y >= max_y) {
        return 0.0;
    }
    vec3 pw = pos + vec3(time * 46.0, 0.0, time * 20.0);
    vec2 w = vec2(
        noise2(pw.xz * 0.00018 + vec2(-13.4, 9.2)) - 0.5,
        noise2(pw.xz * 0.00018 + vec2(7.8, -15.1)) - 0.5
    ) * 1100.0;
    vec2 p = pw.xz + w;
    float m0 = noise2(p * 0.00022 + vec2(31.1, -17.4));
    float m1 = noise2(p * 0.00056 - vec2(8.3, 24.9));
    float macro = m0 * 0.68 + m1 * 0.32;
    float island = smoothstep(0.46, 0.68, macro);
    if (island < 0.005) {
        return 0.0;
    }
    float h = (pos.y - min_y) / max(max_y - min_y, 1.0);
    float v_mask = smoothstep(0.0, 0.22, h) * (1.0 - smoothstep(0.48, 1.0, h));
    float b = 1.0 - abs(noise3(pw * vec3(0.0012, 0.0022, 0.0012) + vec3(0.0, time * 0.036, 0.0)) * 2.0 - 1.0);
    return smoothstep(0.18, 0.64, v_mask * island + (b - 0.45) * 0.26) * 0.72;
}

// Bulut katmanının bir noktaya düşürdüğü hareketli gölge (335..520 m alt katmanla %100 senkron)
float sample_cloud_shadow_at(vec3 pos, vec3 sun_dir, float time) {
    float height_fade = smoothstep(560.0, 350.0, pos.y);
    if (height_fade <= 0.001) {
        return 1.0;
    }
    float t_up = max(415.0 - pos.y, 0.0) / max(sun_dir.y, 0.14);
    vec2 hit_xz = pos.xz + sun_dir.xz * t_up + vec2(time * 28.0, time * 13.0);
    float macro = cloud_macro_2d(hit_xz);
    float overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);
    float th = (1.0 - 0.62 * 0.90) - overcast * 0.22;
    float cover = smoothstep(th - 0.02, th + 0.15, macro) * height_fade;
    return mix(1.0, 0.12, cover);
}

// CSM gölge haritasından tek hızlı donanım PCF örneği (3B ışık süzmeleri / god rays için!)
float sample_csm_visibility(vec3 world_pos, float dist) {
    if (scene.shadow_params.z < 0.5 || dist > scene.shadow_params.y) {
        return 1.0;
    }
    int ci = (dist < scene.shadow_params.x * 0.92) ? 0 : 1;
    vec4 ls = scene.light_vp[ci] * vec4(world_pos, 1.0);
    vec3 proj = ls.xyz / ls.w;
    vec2 uv = proj.xy * 0.5 + 0.5;
    float d = proj.z;
    if (uv.x <= 0.002 || uv.x >= 0.998 || uv.y <= 0.002 || uv.y >= 0.998 || d <= 0.0 || d >= 1.0) {
        return 1.0;
    }
    return texture(shadow_map, vec4(uv, float(ci), d));
}

// Henyey-Greenstein ileri güneş saçılımı
float hg_phase(float cos_theta, float g) {
    float g2 = g * g;
    float denom = max(1.0 + g2 - 2.0 * g * cos_theta, 0.001);
    return (1.0 - g2) / (4.0 * 3.14159265 * pow(denom, 1.5));
}

void main() {
    int mode = int(pc.params.x + 0.5);
    if (mode <= 0) {
        out_color = vec4(0.0);
        return;
    }

    vec2 ndc = v_uv * 2.0 - 1.0;
    vec3 cam_pos = scene.cam_pos_time.xyz;
    float time = scene.cam_pos_time.w;
    vec3 sun_dir = normalize(scene.sun_dir_intensity.xyz);
    // Çapraz 4x4 Bayer dilimlemesini ortadan kaldıran mavi-gürültü benzeri uzaysal IGN titreşimi
    float dither = interleaved_gradient_noise(gl_FragCoord.xy);

    // 1. Derinlik tamponundan kamera-merkezli (RTE) ışın yönü ve arazi mesafesini çöz (0 kayan nokta titremesi!)
    float depth = texture(depth_tex, v_uv).r;
    vec4 p_mid = scene.inv_view_proj * vec4(ndc, 0.5, 1.0);
    vec3 rd = normalize(p_mid.xyz / p_mid.w);

    float max_dist = 26000.0;
    float t_scene = max_dist;
    // D32_SFLOAT gökyüzünde tam 1.0'dır; 0.9999995 eşiği 12+ km uzaktaki dağları bile doğru keser!
    if (depth < 0.9999995) {
        vec4 p_hit = scene.inv_view_proj * vec4(ndc, depth, 1.0);
        vec3 hit_rel = p_hit.xyz / p_hit.w;
        t_scene = min(length(hit_rel), max_dist);
    }

    float min_y = pc.params.y;
    float max_y = pc.params.z;
    float coverage = pc.params.w;

    bool is_day = (sun_dir.y >= 0.0);
    vec3 light_dir = is_day ? sun_dir : -sun_dir;
    float day_t = smoothstep(-0.08, 0.22, sun_dir.y);
    float sunset_t = smoothstep(-0.14, 0.08, sun_dir.y) * (1.0 - smoothstep(0.14, 0.42, sun_dir.y));

    float cos_th = dot(rd, light_dir);
    float cloud_phase = mix(hg_phase(cos_th, 0.72), hg_phase(cos_th, -0.22), 0.34);
    float overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);
    float lightning = scene.wind_params.w;

    vec3 sun_warm = mix(
        vec3(0.032, 0.052, 0.115),
        mix(vec3(1.12, 0.96, 0.80), vec3(1.22, 0.52, 0.20), sunset_t),
        day_t
    ) * (1.0 - overcast * 0.52);
    vec3 sky_top = mix(
        vec3(0.008, 0.014, 0.036),
        mix(vec3(0.76, 0.84, 0.94), vec3(0.82, 0.52, 0.48), sunset_t),
        day_t
    );
    vec3 shadow_cool = mix(
        vec3(0.0025, 0.0045, 0.014),
        mix(vec3(0.22, 0.28, 0.44), vec3(0.20, 0.15, 0.28), sunset_t),
        day_t
    );
    sky_top = mix(sky_top, shadow_cool * 0.80, overcast * 0.56);
    shadow_cool *= (1.0 - overcast * 0.42);

    // sky_hud.frag Rayleigh + Mie gökyüzü ile uyumlu ufuk harmanlaması (lineer HDR)
    float space_t = smoothstep(8000.0, 55000.0, cam_pos.y);
    float atmo_vis = 1.0 - space_t;
    float up_sky = clamp(rd.y, 0.0, 1.0);
    float mu_sky = dot(rd, sun_dir);
    vec3 fog_lin = clamp(scene.fog_color_density.xyz, 0.0, 1.0);
    float twilight_t = smoothstep(-0.22, -0.02, sun_dir.y) * (1.0 - smoothstep(0.02, 0.24, sun_dir.y));

    const vec3 TAU_R = vec3(0.055, 0.130, 0.310);
    const float TAU_M = 0.042;
    vec3 ext_total = TAU_R + vec3(TAU_M);
    float air_view = 1.0 / (max(rd.y, 0.0) + 0.068);
    float air_sun = 1.0 / (max(sun_dir.y, 0.0) + 0.068);
    vec3 T_sun = exp(-ext_total * air_sun) * exp(-max(-sun_dir.y, 0.0) * 14.0);
    vec3 T_view = exp(-ext_total * air_view * 0.85);
    float phase_R = 0.059683 * (1.0 + mu_sky * mu_sky);
    float g2_m = 0.76 * 0.76;
    float phase_M = min((1.0 - g2_m) / (4.0 * 3.14159265 * pow(max(1.0 + g2_m - 2.0 * 0.76 * mu_sky, 0.001), 1.5)), 2.4);
    vec3 single_sc = 20.0 * T_sun * (1.0 - T_view) * ((TAU_R * phase_R + vec3(TAU_M * phase_M)) / ext_total);

    vec3 multi_day = mix(vec3(0.18, 0.34, 0.56), vec3(0.032, 0.105, 0.34), pow(up_sky, 0.55));
    vec3 multi_tw = mix(vec3(0.11, 0.06, 0.14), vec3(0.012, 0.022, 0.065), pow(up_sky, 0.45));
    vec3 multi_ng = mix(vec3(0.004, 0.008, 0.020), vec3(0.0018, 0.0038, 0.011), pow(up_sky, 0.55));
    vec3 sky_hor_exact = single_sc + mix(mix(multi_ng, multi_day, day_t), multi_tw, twilight_t * 0.72);
    float hor_blend = pow(1.0 - up_sky, 6.0) * mix(0.28, 0.45, day_t);
    sky_hor_exact = mix(sky_hor_exact, fog_lin * mix(1.0, 0.85, sunset_t), hor_blend) * atmo_vis;
    if (rd.y < 0.0) {
        vec3 ground_fog = mix(vec3(0.0015, 0.003, 0.008), fog_lin * 0.42, day_t * atmo_vis);
        sky_hor_exact = mix(mix(sky_hor_exact, fog_lin * atmo_vis, 0.35) * 0.88, ground_fog, clamp(-rd.y * 2.5, 0.0, 1.0));
    }
    float precip_oc = overcast * atmo_vis;
    if (precip_oc > 0.01) {
        vec3 storm_sky = mix(vec3(0.006, 0.009, 0.015), vec3(0.11, 0.13, 0.17), day_t);
        sky_hor_exact = mix(sky_hor_exact, storm_sky * atmo_vis, precip_oc * 0.72);
    }
    if (lightning > 0.001) {
        sky_hor_exact += vec3(0.55, 0.72, 1.0) * lightning * 0.95 * atmo_vis;
    }

    // 2. Çift 3B Küresel Bulut Kabuğu:
    //    - Alt Katman: 1,450..3,050 m dev kümülüs / stratokümülüs
    //    - Orta Katman: 5,200..6,500 m altokümülüs / örs bulutları (5-6 km uçuşta içinden geçilir!)
    vec3 accum_light = vec3(0.0);
    float transmittance = 1.0;

    float PLANET_R = max(scene.planet_seed_params.x, 1000.0);
    const float MID_MIN_Y = 820.0;
    const float MID_MAX_Y = 1150.0;
    float cam_y = cam_pos.y;
    float b_c = (PLANET_R + cam_y) * rd.y;

    // Alt kabuk kesişimi
    float t0_lo = 0.0, t1_lo = max_dist;
    bool hit_lo = false;
    {
        float c_in = (cam_y - min_y) * (2.0 * PLANET_R + cam_y + min_y);
        float c_out = (cam_y - max_y) * (2.0 * PLANET_R + cam_y + max_y);
        float d_in = b_c * b_c - c_in;
        float d_out = b_c * b_c - c_out;
        if (d_out > 0.0 && cam_y < 42000.0) {
            float sq_out = sqrt(d_out);
            float out_near = max(0.0, -b_c - sq_out);
            float out_far = -b_c + sq_out;
            if (out_far > 0.5) {
                if (cam_y < min_y) {
                    t0_lo = max(0.0, (d_in > 0.0) ? (-b_c + sqrt(d_in)) : 0.0);
                    t1_lo = min(max_dist, out_far);
                } else if (cam_y > max_y) {
                    t0_lo = out_near;
                    float in_near = (d_in > 0.0) ? (-b_c - sqrt(d_in)) : out_far;
                    t1_lo = min(max_dist, (in_near > t0_lo) ? in_near : out_far);
                } else {
                    t0_lo = 0.0;
                    float in_near = (d_in > 0.0) ? (-b_c - sqrt(d_in)) : out_far;
                    t1_lo = min(max_dist, (in_near > 0.5) ? in_near : out_far);
                }
                hit_lo = (t1_lo > t0_lo + 0.5) && (t0_lo < t_scene);
            }
        }
    }

    // Orta 5.2..6.5 km kabuk kesişimi
    float t0_mid = 0.0, t1_mid = max_dist;
    bool hit_mid = false;
    {
        float c_in = (cam_y - MID_MIN_Y) * (2.0 * PLANET_R + cam_y + MID_MIN_Y);
        float c_out = (cam_y - MID_MAX_Y) * (2.0 * PLANET_R + cam_y + MID_MAX_Y);
        float d_in = b_c * b_c - c_in;
        float d_out = b_c * b_c - c_out;
        if (d_out > 0.0 && cam_y < 42000.0) {
            float sq_out = sqrt(d_out);
            float out_near = max(0.0, -b_c - sq_out);
            float out_far = -b_c + sq_out;
            if (out_far > 0.5) {
                if (cam_y < MID_MIN_Y) {
                    t0_mid = max(0.0, (d_in > 0.0) ? (-b_c + sqrt(d_in)) : 0.0);
                    t1_mid = min(max_dist, out_far);
                } else if (cam_y > MID_MAX_Y) {
                    t0_mid = out_near;
                    float in_near = (d_in > 0.0) ? (-b_c - sqrt(d_in)) : out_far;
                    t1_mid = min(max_dist, (in_near > t0_mid) ? in_near : out_far);
                } else {
                    t0_mid = 0.0;
                    float in_near = (d_in > 0.0) ? (-b_c - sqrt(d_in)) : out_far;
                    t1_mid = min(max_dist, (in_near > 0.5) ? in_near : out_far);
                }
                hit_mid = (t1_mid > t0_mid + 0.5) && (t0_mid < t_scene);
            }
        }
    }

    // Yakından uzağa (front-to-back) sıralı 2 kabuk (Mode 1/2: Sıkı Pamuksu Kümülüs, Mode 3: Kübik 3B Voksel Bulutlar)
    if (mode == 3) {
        if (hit_lo) {
            const float VOX = 12.0;
            vec3 wind = vec3(time * 28.0, 0.0, time * 13.0);
            vec3 cam_w = cam_pos + wind;
            float t_start = max(t0_lo, 0.25);
            float t_end = min(t1_lo, min(t_scene, t0_lo + 4800.0));
            if (t_end > t_start) {
                vec3 p0 = cam_w + rd * t_start;
                ivec3 cell = ivec3(floor(p0 / VOX));
                ivec3 step_dir = ivec3(
                    (rd.x >= 0.0) ? 1 : -1,
                    (rd.y >= 0.0) ? 1 : -1,
                    (rd.z >= 0.0) ? 1 : -1
                );
                vec3 inv_rd = vec3(
                    (abs(rd.x) > 1e-6) ? (1.0 / rd.x) : 1e12,
                    (abs(rd.y) > 1e-6) ? (1.0 / rd.y) : 1e12,
                    (abs(rd.z) > 1e-6) ? (1.0 / rd.z) : 1e12
                );
                vec3 next_bound = (vec3(cell) + max(vec3(step_dir), vec3(0.0))) * VOX;
                vec3 t_max = (next_bound - p0) * inv_rd;
                vec3 t_delta = abs(VOX * inv_rd);
                vec3 hit_normal = vec3(0.0, (rd.y >= 0.0) ? -1.0 : 1.0, 0.0);
                float t_cur = t_start;

                for (int i = 0; i < 110; ++i) {
                    float h_frac = 0.0;
                    if (sample_cloud_voxel(cell, VOX, cam_w.xz, PLANET_R, min_y, max_y, coverage, overcast, h_frac)) {
                        // Küp yüzü normali + komşu voksellere doğru kısa güneş öz-gölgesi
                        float sun_occ = 0.0;
                        float tmp_h = 0.0;
                        ivec3 l1 = ivec3(round(light_dir * 1.5));
                        ivec3 l2 = ivec3(round(light_dir * 3.5));
                        ivec3 l3 = ivec3(round(light_dir * 7.0));
                        if (sample_cloud_voxel(cell + l1, VOX, cam_w.xz, PLANET_R, min_y, max_y, coverage, overcast, tmp_h)) sun_occ += 0.44;
                        if (sample_cloud_voxel(cell + l2, VOX, cam_w.xz, PLANET_R, min_y, max_y, coverage, overcast, tmp_h)) sun_occ += 0.36;
                        if (sample_cloud_voxel(cell + l3, VOX, cam_w.xz, PLANET_R, min_y, max_y, coverage, overcast, tmp_h)) sun_occ += 0.28;

                        float ndl = max(dot(hit_normal, light_dir), 0.0);
                        float dir_shade = (hit_normal.y > 0.5)
                            ? 1.00
                            : ((hit_normal.y < -0.5) ? 0.48 : mix(0.74, 0.90, abs(hit_normal.x)));
                        float light_energy = max(exp(-sun_occ * 1.45), 0.16);

                        vec3 direct = sun_warm * (0.36 + 0.88 * ndl + 0.42 * cloud_phase) * light_energy;
                        vec3 amb = mix(
                            shadow_cool * 0.44,
                            sky_top * 0.96,
                            clamp(h_frac * 0.65 + (hit_normal.y * 0.5 + 0.5) * 0.35, 0.0, 1.0)
                        );
                        vec3 vox_col = (direct + amb) * dir_shade * 0.88;
                        vox_col += vec3(0.62, 0.78, 1.05) * lightning * (0.28 + 0.55 * (1.0 - h_frac));

                        float dist_fade = exp(-t_cur * 0.00016);
                        vox_col = mix(sky_hor_exact, vox_col, dist_fade);

                        float near_fade = smoothstep(3.0, 20.0, t_cur);
                        float far_fade = 1.0 - smoothstep(3400.0, 4800.0, t_cur);
                        float alpha = 0.95 * near_fade * far_fade;
                        accum_light = vox_col * alpha;
                        transmittance = 1.0 - alpha;
                        break;
                    }

                    float t_rel;
                    if (t_max.x < t_max.y) {
                        if (t_max.x < t_max.z) {
                            t_rel = t_max.x;
                            t_max.x += t_delta.x;
                            cell.x += step_dir.x;
                            hit_normal = vec3(-float(step_dir.x), 0.0, 0.0);
                        } else {
                            t_rel = t_max.z;
                            t_max.z += t_delta.z;
                            cell.z += step_dir.z;
                            hit_normal = vec3(0.0, 0.0, -float(step_dir.z));
                        }
                    } else {
                        if (t_max.y < t_max.z) {
                            t_rel = t_max.y;
                            t_max.y += t_delta.y;
                            cell.y += step_dir.y;
                            hit_normal = vec3(0.0, -float(step_dir.y), 0.0);
                        } else {
                            t_rel = t_max.z;
                            t_max.z += t_delta.z;
                            cell.z += step_dir.z;
                            hit_normal = vec3(0.0, 0.0, -float(step_dir.z));
                        }
                    }
                    t_cur = t_start + t_rel;
                    if (t_cur >= t_end) {
                        break;
                    }
                }
            }
        }
    } else {
        bool mid_first = (hit_mid && (!hit_lo || t0_mid < t0_lo));
        for (int pass = 0; pass < 2; ++pass) {
            if (transmittance < 0.02) {
                break;
            }
            bool do_mid = (pass == 0) ? mid_first : !mid_first;
            if (do_mid) {
                if (!hit_mid) continue;
                float march_len = min(t1_mid - t0_mid, 6800.0);
                int steps = (mode >= 2) ? 12 : 8;
                float base_dt = march_len / float(steps);
                for (int i = 0; i < steps; ++i) {
                    if (transmittance < 0.02) break;
                    float t_start = t0_mid + float(i) * base_dt;
                    if (t_start >= t_scene) break;
                    float t_end = min(t_start + base_dt, t_scene);
                    float dt = max(t_end - t_start, 0.25);
                    float t = t_start + dither * dt;

                    vec3 pos_raw = cam_pos + rd * t;
                    vec2 rel_xz = pos_raw.xz - cam_pos.xz;
                    float sph_alt = pos_raw.y + dot(rel_xz, rel_xz) / (2.0 * PLANET_R);
                    vec3 pos = vec3(pos_raw.x, sph_alt, pos_raw.z);
                    float dens = sample_mid_cloud_density(pos, MID_MIN_Y, MID_MAX_Y, time);
                    if (dens > 0.004) {
                        float sun_occ = sample_mid_cloud_density(pos + light_dir * 160.0, MID_MIN_Y, MID_MAX_Y, time) * 1.05;
                        float beer = exp(-sun_occ * 1.65);
                        float light_energy = max(beer * 1.05, 0.18);
                        float h_frac = clamp((pos.y - MID_MIN_Y) / (MID_MAX_Y - MID_MIN_Y), 0.0, 1.0);
                        vec3 direct = sun_warm * (0.72 + 1.35 * cloud_phase) * light_energy;
                        vec3 amb = mix(shadow_cool * 0.48, sky_top * 0.98, pow(h_frac, 0.65));
                        vec3 scatter = (direct + amb) * 0.78;
                        scatter += vec3(0.62, 0.78, 1.05) * lightning * (0.28 + 0.55 * (1.0 - h_frac));
                        float dist_fade = exp(-t * 0.00010);
                        scatter = mix(sky_hor_exact, scatter, dist_fade);
                        float near_fade = smoothstep(4.0, 42.0, t);
                        float far_fade = 1.0 - smoothstep(18500.0, 25500.0, t);
                        float step_ext = dens * near_fade * far_fade * dt * 0.011;
                        float step_trans = exp(-step_ext);
                        accum_light += transmittance * scatter * (1.0 - step_trans);
                        transmittance *= step_trans;
                    }
                }
            } else {
                if (!hit_lo) continue;
                float march_len = min(t1_lo - t0_lo, 5800.0);
                int steps = (mode >= 2) ? 38 : 26;
                float base_dt = march_len / float(steps);
                for (int i = 0; i < steps; ++i) {
                    if (transmittance < 0.02) break;
                    float t_start = t0_lo + float(i) * base_dt;
                    if (t_start >= t_scene) break;
                    float t_end = min(t_start + base_dt, t_scene);
                    float dt = max(t_end - t_start, 0.25);
                    float t = t_start + dither * dt;

                    vec3 pos_raw = cam_pos + rd * t;
                    vec2 rel_xz = pos_raw.xz - cam_pos.xz;
                    float sph_alt = pos_raw.y + dot(rel_xz, rel_xz) / (2.0 * PLANET_R);
                    vec3 pos = vec3(pos_raw.x, sph_alt, pos_raw.z);
                    float dens = sample_cloud_density(pos, min_y, max_y, time, coverage, overcast);
                    if (dens > 0.004) {
                        float sun_occ = 0.0;
                        sun_occ += sample_cloud_density(pos + light_dir * 28.0, min_y, max_y, time, coverage, overcast) * 0.70;
                        sun_occ += sample_cloud_density(pos + light_dir * 85.0, min_y, max_y, time, coverage, overcast) * 0.95;
                        sun_occ += sample_cloud_density(pos + light_dir * 210.0, min_y, max_y, time, coverage, overcast) * 1.15;

                        float beer = max(exp(-sun_occ * (1.85 + overcast * 0.45)), exp(-sun_occ * 0.48) * 0.22);
                        float powder = 1.0 - 0.58 * exp(-dens * 3.4);
                        float light_energy = max(beer * mix(0.55, 1.42, powder), 0.08);

                        float h_frac = clamp((pos.y - min_y) / max(max_y - min_y, 1.0), 0.0, 1.0);
                        vec3 direct = sun_warm * (0.72 + 1.68 * cloud_phase) * light_energy;
                        vec3 anvil_base = mix(shadow_cool * 0.26, shadow_cool * 0.42, h_frac);
                        vec3 amb = mix(mix(shadow_cool * 0.34, anvil_base, overcast), sky_top * 0.98, pow(h_frac, 0.65));
                        vec3 scatter = (direct + amb) * 0.80;
                        scatter += vec3(0.62, 0.78, 1.05) * lightning * (0.28 + 0.55 * (1.0 - h_frac));

                        float dist_fade = exp(-t * 0.00013);
                        scatter = mix(sky_hor_exact, scatter, dist_fade);

                        float near_fade = smoothstep(4.0, 28.0, t);
                        float far_fade = 1.0 - smoothstep(17500.0, 25000.0, t);
                        float step_ext = dens * near_fade * far_fade * dt * 0.044;
                        float step_trans = exp(-step_ext);
                        accum_light += transmittance * scatter * (1.0 - step_trans);
                        transmittance *= step_trans;
                    }
                }
            }
        }
    }

    float cloud_alpha = clamp(1.0 - transmittance, 0.0, 0.97);

    // 3. Su Altı Hacimsel Işık Süzmeleri (berrak su içinde zarif ışık şeritleri!) veya Hava Işık Süzmeleri
    vec3 god_rays = vec3(0.0);
    bool cam_in_water = (scene.planet_seed_params.w < -0.5);
    float sub_t = cam_in_water ? smoothstep(64.25, 63.35, cam_pos.y) : 0.0;
    if (sub_t > 0.001) {
        // Su altındayken üstteki gökyüzü bulutlarını doğal su filtresinden geçir (yapay beyaz kalmasın!)
        float snell_c = smoothstep(0.32, 0.72, rd.y);
        cloud_alpha *= mix(1.0, snell_c * 0.32, sub_t);
        accum_light *= mix(vec3(1.0), vec3(0.28, 0.56, 0.68), sub_t);

        float t_surf = (rd.y > 1e-4) ? (64.0 - cam_pos.y) / rd.y : 75.0;
        float uw_end = min(min(t_scene, t_surf), 68.0);
        if (uw_end > 1.2 && light_dir.y > 0.04) {
            int uw_steps = (mode >= 2) ? 24 : 16;
            float u_dt = (uw_end - 1.0) / float(uw_steps);
            float uw_phase = 0.14 + hg_phase(cos_th, 0.68) * 1.35;
            vec3 uw_accum = vec3(0.0);
            for (int i = 0; i < uw_steps; ++i) {
                float ut = 1.0 + (float(i) + dither) * u_dt;
                vec3 up = cam_pos + rd * ut;
                float depth_below = max(64.0 - up.y, 0.0);
                float t_up_s = depth_below / max(light_dir.y, 0.18);
                vec2 surf_p = up.xz + light_dir.xz * t_up_s;
                float w_a = sin(surf_p.x * 0.48 + time * 1.35 + sin(surf_p.y * 0.42 - time * 0.95));
                float w_b = cos(surf_p.y * 0.52 - time * 1.10 + cos(surf_p.x * 0.37 + time * 1.25));
                // Yüksek kontrastlı ince şeritler (düz sis yerine gerçek süzülen ışık huzmeleri!)
                float beam_focus = pow(clamp((w_a * w_b) * 0.5 + 0.5, 0.0, 1.0), 4.2);
                float vis_csm = sample_csm_visibility(rd * ut, ut);
                float vis_cld = sample_cloud_shadow_at(up, light_dir, time);
                float depth_atten = exp(-depth_below * 0.052);
                vec3 beam_tint = mix(vec3(0.32, 0.78, 0.80), vec3(0.08, 0.42, 0.72), clamp(depth_below / 28.0, 0.0, 1.0));
                uw_accum += beam_tint * (0.04 + 1.85 * beam_focus) * vis_csm * vis_cld * depth_atten * u_dt;
            }
            float sun_vis = smoothstep(0.04, 0.16, light_dir.y);
            float day_boost = is_day ? 1.0 : 0.22;
            god_rays = (uw_accum / 56.0) * uw_phase * sun_vis * day_boost * sub_t;
            god_rays = clamp(god_rays, vec3(0.0), vec3(0.34));
        }
    } else {
        // Bulut aralıklarından vadiye ve gökyüzüne uzanan hacimsel ışık süzmeleri (God Rays / Crepuscular Rays!)
        float shaft_end = min(t_scene, 2400.0);
        float sun_cone = smoothstep(0.18, 0.94, cos_th);
        if (shaft_end > 8.0 && light_dir.y > 0.04 && sun_cone > 0.005) {
            int ray_steps = (mode >= 2) ? 10 : 7;
            float r_dt = (shaft_end - 6.0) / float(ray_steps);
            float shaft_phase = sun_cone * (0.18 + hg_phase(cos_th, 0.72) * 1.65);
            float shaft_accum = 0.0;
            for (int i = 0; i < ray_steps; ++i) {
                float rt = 6.0 + (float(i) + dither) * r_dt;
                vec3 rp = cam_pos + rd * rt;
                float vis_terrain = (scene.shadow_params.z > 0.5 && rt < scene.shadow_params.y)
                    ? sample_csm_visibility(rd * rt, rt)
                    : 1.0;
                float vis_cloud = sample_cloud_shadow_at(rp, light_dir, time);
                // Yalnızca bulut boşluklarından geçen güneş ışını sütunu belirgin parlar
                float beam_contrast = smoothstep(0.25, 0.95, vis_cloud);
                float alt_density = exp(-max(rp.y - 80.0, 0.0) * 0.00095);
                shaft_accum += vis_terrain * beam_contrast * alt_density * r_dt;
            }
            float shaft_vis = smoothstep(0.04, 0.14, light_dir.y);
            float shaft_strength = (shaft_accum / 780.0) * shaft_phase * (is_day ? 1.15 : 0.24) * shaft_vis;
            shaft_strength *= (1.0 - overcast * 0.80);
            vec3 shaft_col = is_day ? mix(vec3(1.04, 0.85, 0.54), vec3(1.06, 0.66, 0.34), sunset_t) : vec3(0.42, 0.56, 0.88);
            god_rays = shaft_col * clamp(shaft_strength, 0.0, 0.68);
        }
    }

    float max_ray_a = mix(0.42, 0.26, sub_t);
    float ray_alpha = clamp(max(god_rays.r, max(god_rays.g, god_rays.b)) * 0.85, 0.0, max_ray_a);
    float total_alpha = clamp(cloud_alpha + ray_alpha * (1.0 - cloud_alpha * 0.65), 0.0, 0.98);
    if (total_alpha < 0.003) {
        out_color = vec4(0.0);
        return;
    }

    vec3 combined_light = accum_light + god_rays * (0.45 + 0.55 * transmittance);
    // Ön-çarpımlı (premultiplied) lineer HDR çıkış: yarım çözünürlüklü bilinear büyütmede sıfır kenar halesi!
    out_color = vec4(max(combined_light, vec3(0.0)), total_alpha);
}
