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
    vec4 params; // x: cloud_mode (0=off, 1=med, 2=ultra), y: cloud_min_y, z: cloud_max_y, w: coverage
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

// Çok ölçekli prosedürel bulut haritası: dev kıtasal kümülüs kütleleri + orta ve küçük parçalar
float cloud_macro_2d(vec2 xz) {
    vec2 w = vec2(
        noise2(xz * 0.00095 + vec2(5.2, -3.7)) - 0.5,
        noise2(xz * 0.00095 + vec2(-8.1, 6.4)) - 0.5
    ) * 260.0;
    vec2 p = xz + w;
    float giant = noise2(p * 0.00078 + vec2(3.1, -7.4));  // ~1.3 km dev ana bulut kütleleri
    float med   = noise2(p * 0.00185 + vec2(17.3, -9.1)); // ~540 m orta kümülüsler
    float small = noise2(p * 0.00460 + vec2(-5.4, 23.7)); // ~220 m küçük kenar tutamları
    return giant * 0.56 + med * 0.28 + small * 0.16;
}

// Sıkı, kabartmalı, çok katmanlı 3B kümülüs + alçak bulut denizi (stratus) yoğunluğu
float sample_cloud_density(vec3 pos, float min_y, float max_y, float time, float coverage, float overcast, bool fine_detail) {
    if (pos.y <= min_y || pos.y >= max_y) {
        return 0.0;
    }

    // Sabit akış hızı (değişken rüzgar*t çarpımı yüzünden bulutların geri-ileri zıplamasını kalıcı engeller!)
    const vec2 wind_vel = vec2(22.0, 10.0);
    vec3 wind = vec3(wind_vel.x * time, 0.0, wind_vel.y * time);
    vec3 pw = pos + wind;

    float span_y = max(max_y - min_y, 240.0);
    float h_shell = clamp((pos.y - min_y) / span_y, 0.0, 1.0);

    float macro = cloud_macro_2d(pw.xz);
    float eff_cov = clamp(coverage + overcast * 0.14, 0.05, 0.96);
    float threshold = 1.0 - eff_cov * 0.80;
    float island = smoothstep(threshold - 0.06, threshold + 0.16, macro);

    // Alçak Alp zirvelerini (~180..240 m) yumuşakça saran puslu bulut denizi (stratus) katmanı
    float sea_mask = 0.0;
    if (h_shell < 0.44) {
        float sea_n = noise2(pw.xz * 0.00062 + vec2(37.1, -24.8)) * 0.65
                    + noise2(pw.xz * 0.00175 - vec2(14.2, 29.6)) * 0.35;
        float sea_macro = mix(macro, sea_n, 0.45);
        float sea_th = 1.0 - clamp(eff_cov * 0.92 + 0.08, 0.10, 0.96);
        float sea_cov = smoothstep(sea_th - 0.10, sea_th + 0.18, sea_macro);
        float sea_v = smoothstep(0.0, 0.14, h_shell) * (1.0 - smoothstep(0.18, 0.44, h_shell));
        sea_mask = sea_cov * sea_v;
    }

    // Boşluk erken çıkışı: hiçbir 3B gürültü hesaplamadan atla!
    if (island < 0.005 && sea_mask < 0.005) {
        return 0.0;
    }

    float cum_dens = 0.0;
    if (island >= 0.005) {
        // Her bulut kütlesine geniş Y irtifa farkı ve kalınlık çeşitliliği
        float alt_rnd = noise2(pw.xz * 0.00085 + vec2(41.2, -19.7)) * 0.70
                      + noise2(pw.xz * 0.00220 - vec2(15.3, 27.1)) * 0.30;
        float thick_rnd = noise2(pw.xz * 0.00110 - vec2(12.5, 31.4));
        float local_min_y = mix(min_y + span_y * 0.08, min_y + span_y * 0.48, alt_rnd) * (1.0 - overcast * 0.08);
        float storm_boost = mix(1.0, 1.24, overcast * smoothstep(0.45, 0.90, island));
        float local_thick = mix(span_y * 0.28, span_y * 0.84, thick_rnd * (0.35 + 0.65 * island)) * storm_boost;
        float local_max_y = min(local_min_y + local_thick, max_y);

        float h = (pos.y - local_min_y) / max(local_max_y - local_min_y, 1.0);
        if (h > 0.001 && h < 0.999) {
            // Puslu yumuşak taban + yukarıda sıkı kubbeli karnabahar kümülüs + fırtına örsü
            float top_h = mix(0.60, 1.0, island);
            float bottom_soft = smoothstep(0.0, 0.20, h);
            float dome_top = 1.0 - smoothstep(top_h * 0.42, top_h, h);
            float anvil_band = smoothstep(0.62, 0.86, h) * (1.0 - smoothstep(0.90, 1.0, h));
            float anvil_strength = (overcast * 0.42 + smoothstep(0.68, 0.95, island) * 0.20) * anvil_band;
            float vertical_mask = clamp(bottom_soft * dome_top + anvil_strength, 0.0, 1.0);
            if (vertical_mask > 0.005) {
                // Çok oktavlı kabartmalı pamuksu erozyon (220 m ana lob + 82 m kümeler + ULTRA 34 m kıvrımlar)
                vec3 evo0 = vec3(0.0, time * 0.036, time * 0.015);
                vec3 evo1 = vec3(-time * 0.024, time * 0.055, 0.0);
                float p0 = noise3(pw * vec3(0.0042, 0.0058, 0.0042) + evo0);
                float p1 = noise3(pw * vec3(0.0112, 0.0142, 0.0112) + vec3(11.7, -4.3, 8.2) + evo1);
                float b0 = pow(clamp(1.0 - abs(p0 * 2.0 - 1.0), 0.0, 1.0), 0.78);
                float b1 = 1.0 - abs(p1 * 2.0 - 1.0);
                float b2 = 0.5;
                if (fine_detail) {
                    float p2 = noise3(pw * vec3(0.0255, 0.0305, 0.0255) + vec3(-6.1, 14.9, -3.4));
                    b2 = 1.0 - abs(p2 * 2.0 - 1.0);
                }
                float billow_fbm = b0 * 0.58 + b1 * 0.28 + b2 * 0.14;
                // Altta daha puslu yumuşak erozyon, üstte belirgin karnabahar tepeleri
                float height_erode = mix(0.46, 0.34, smoothstep(0.12, 0.65, h));
                float base_shape = vertical_mask * mix(island, max(island, 0.58), anvil_strength);
                float eroded = base_shape - (1.0 - billow_fbm) * height_erode;
                cum_dens = smoothstep(0.04, 0.52, eroded);
            }
        }
    }

    float sea_dens = 0.0;
    if (sea_mask >= 0.005) {
        // Yatay esnetilmiş ipeksi bulut denizi dalgaları
        vec3 sea_evo = vec3(time * 0.014, time * 0.020, -time * 0.012);
        float s0 = noise3(pw * vec3(0.0034, 0.0095, 0.0034) + vec3(21.4, -7.2, 13.8) + sea_evo);
        float sb0 = pow(clamp(1.0 - abs(s0 * 2.0 - 1.0), 0.0, 1.0), 0.85);
        float sb1 = 0.5;
        if (fine_detail) {
            float s1 = noise3(pw * vec3(0.0098, 0.0220, 0.0098) + vec3(-9.3, 5.1, -17.6));
            sb1 = 1.0 - abs(s1 * 2.0 - 1.0);
        }
        float sea_wisp = sb0 * 0.68 + sb1 * 0.32;
        sea_dens = smoothstep(0.10, 0.62, sea_mask * (0.52 + 0.68 * sea_wisp)) * 0.62;
    }

    // Kümülüs kuleleri bulut denizinin içinden doğal biçimde yükselir
    return clamp(cum_dens + sea_dens * (1.0 - cum_dens * 0.72), 0.0, 1.0);
}

// Hızlı öz-gölge örneği (hafif 2-oktav 2B makro + bulut denizi + isteğe bağlı 1x noise3)
float sample_cloud_occ(vec3 pos, float min_y, float max_y, float time, float coverage, float overcast, bool use_3d) {
    if (pos.y <= min_y || pos.y >= max_y) {
        return 0.0;
    }
    // Sabit akış hızı (değişken rüzgar*t çarpımı yüzünden bulutların geri-ileri zıplamasını kalıcı engeller!)
    const vec2 wind_vel = vec2(22.0, 10.0);
    vec3 pw = pos + vec3(wind_vel.x * time, 0.0, wind_vel.y * time);
    float macro = noise2(pw.xz * 0.00195) * 0.65
                + noise2(pw.xz * 0.00440 + vec2(17.3, -9.1)) * 0.35;
    float eff_cov = clamp(coverage + overcast * 0.14, 0.05, 0.96);
    float threshold = 1.0 - eff_cov * 0.80;
    float island = smoothstep(threshold - 0.06, threshold + 0.16, macro);
    float span_y = max(max_y - min_y, 100.0);
    float h = clamp((pos.y - min_y) / span_y, 0.0, 1.0);
    float sea_occ = (h < 0.44)
        ? smoothstep(0.0, 0.14, h) * (1.0 - smoothstep(0.18, 0.44, h)) * smoothstep(threshold - 0.16, threshold + 0.14, macro) * 0.48
        : 0.0;
    if (island < 0.005 && sea_occ < 0.005) {
        return 0.0;
    }
    float v_mask = smoothstep(0.0, 0.18, h) * (1.0 - smoothstep(0.46, 1.0, h));
    float base = max(v_mask * island, sea_occ);
    if (base < 0.005) {
        return 0.0;
    }
    if (!use_3d) {
        return smoothstep(0.10, 0.56, base);
    }
    float p0 = noise3(pw * vec3(0.0042, 0.0058, 0.0042) + vec3(0.0, time * 0.036, time * 0.015));
    float b0 = pow(clamp(1.0 - abs(p0 * 2.0 - 1.0), 0.0, 1.0), 0.78);
    return smoothstep(0.08, 0.52, base - (1.0 - b0) * 0.30);
}

// Orta İrtifa 3B Altokümülüs / Örs Katmanı (5,200..6,500 m — zamanla evrilen jet-stream üst tabakası)
float sample_mid_cloud_density(vec3 pos, float min_y, float max_y, float time) {
    if (pos.y <= min_y || pos.y >= max_y) {
        return 0.0;
    }
    vec3 pw = pos + vec3(time * 46.0, 0.0, time * 20.0);
    vec2 w = vec2(
        noise2(pw.xz * 0.00038 + vec2(-13.4, 9.2)) - 0.5,
        noise2(pw.xz * 0.00038 + vec2(7.8, -15.1)) - 0.5
    ) * 480.0;
    vec2 p = pw.xz + w;
    float m0 = noise2(p * 0.00048 + vec2(31.1, -17.4));
    float m1 = noise2(p * 0.00125 - vec2(8.3, 24.9));
    float macro = m0 * 0.64 + m1 * 0.36;
    float island = smoothstep(0.50, 0.72, macro);
    if (island < 0.005) {
        return 0.0;
    }
    float h = (pos.y - min_y) / max(max_y - min_y, 1.0);
    float v_mask = smoothstep(0.0, 0.22, h) * (1.0 - smoothstep(0.48, 1.0, h));
    float b = 1.0 - abs(noise3(pw * vec3(0.0012, 0.0022, 0.0012) + vec3(0.0, time * 0.036, 0.0)) * 2.0 - 1.0);
    return smoothstep(0.18, 0.64, v_mask * island + (b - 0.45) * 0.26) * 0.72;
}

// Bulut katmanının bir noktaya düşürdüğü hareketli gölge (alt katmanla %100 senkron)
float sample_cloud_shadow_at(vec3 pos, vec3 sun_dir, float time, float min_y, float max_y, float coverage) {
    float fade_lo = max(min_y + 15.0, 180.0);
    float fade_hi = max_y + 40.0;
    float height_fade = smoothstep(fade_hi, fade_lo, pos.y);
    if (height_fade <= 0.001) {
        return 1.0;
    }
    float cloud_mid_y = 0.5 * (min_y + max_y);
    float t_up = max(cloud_mid_y - pos.y, 0.0) / max(sun_dir.y, 0.14);
    // Sabit akış hızı (değişken rüzgar*t çarpımı yüzünden bulutların geri-ileri zıplamasını kalıcı engeller!)
    const vec2 wind_vel = vec2(22.0, 10.0);
    vec2 hit_xz = pos.xz + sun_dir.xz * t_up + wind_vel * time;
    float macro = cloud_macro_2d(hit_xz);
    float overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);
    float th = (1.0 - coverage * 0.82) - overcast * 0.12;
    float cover = smoothstep(th - 0.04, th + 0.20, macro) * height_fade;
    return mix(1.0, 0.38, cover);
}

// CSM gölge haritasından yumuşak kenarlı donanım PCF örneği (kutu sınırı kesintisi yapmaz!)
float sample_csm_visibility(vec3 world_pos, float dist) {
    if (scene.shadow_params.z < 0.5 || dist >= scene.shadow_params.y) {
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
    float raw_vis = texture(shadow_map, vec4(uv, float(ci), d));
    float uv_edge = min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
    float d_edge = min(d, 1.0 - d);
    float box_fade = smoothstep(0.002, 0.14, uv_edge) * smoothstep(0.0, 0.10, d_edge);
    float dist_fade = 1.0 - smoothstep(scene.shadow_params.y * 0.72, scene.shadow_params.y, dist);
    return mix(1.0, raw_vis, box_fade * dist_fade);
}

// Henyey-Greenstein ileri/geri güneş saçılımı (çift loblu çoklu-saçılım için)
float hg_phase(float cos_theta, float g) {
    float g2 = g * g;
    float denom = max(1.0 + g2 - 2.0 * g * cos_theta, 0.001);
    return (1.0 - g2) / (4.0 * 3.14159265 * pow(denom, 1.5));
}

float dual_lobe_hg(float cos_theta, float g_fwd, float g_back, float back_weight) {
    return mix(hg_phase(cos_theta, g_fwd), hg_phase(cos_theta, g_back), back_weight);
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
    // Saf mavi-gürültü benzeri IGN titreşimi (beyaz gürültü kumlanması 0; post_process 3x3 bilateral ile ipeksi erir!)
    float dither = interleaved_gradient_noise(gl_FragCoord.xy);

    float min_y = pc.params.y;
    float max_y = pc.params.z;
    float coverage = pc.params.w;

    // 1. Derinlik tamponundan kamera-merkezli (RTE) ışın yönü ve arazi mesafesini çöz.
    //    Kamera bulutların altındayken 2x2 tam-çözünürlük derinliğin maksimumunu al:
    //    böylece ağaç/kuş kenarındaki gökyüzü pikselleri asla boş kalmaz (0 mavi hare!)
    //    ve tamamen ön-plan olan piksellerde ışın yürütme hiç çalışmaz (~%60 daha hızlı!).
    vec4 d4 = textureGather(depth_tex, v_uv, 0);
    float depth_max = max(max(d4.x, d4.y), max(d4.z, d4.w));
    bool cam_in_water_early = (scene.planet_seed_params.w < -0.5);
    bool below_clouds_early = (cam_pos.y < min_y - 12.0);
    float depth = below_clouds_early ? depth_max : texture(depth_tex, v_uv).r;
    if (below_clouds_early && !cam_in_water_early && depth < 0.9999995) {
        out_color = vec4(0.0);
        return;
    }

    vec4 p_mid = scene.inv_view_proj * vec4(ndc, 0.5, 1.0);
    vec3 rd = normalize(p_mid.xyz / p_mid.w);

    float max_dist = 26000.0;
    float t_scene = max_dist;
    if (depth < 0.9999995) {
        vec4 p_hit = scene.inv_view_proj * vec4(ndc, depth, 1.0);
        vec3 hit_rel = p_hit.xyz / p_hit.w;
        t_scene = min(length(hit_rel), max_dist);
    }

    bool is_day = (sun_dir.y >= 0.0);
    vec3 light_dir = is_day ? sun_dir : -sun_dir;
    float day_t = smoothstep(-0.08, 0.22, sun_dir.y);
    float sunset_t = smoothstep(-0.14, 0.08, sun_dir.y) * (1.0 - smoothstep(0.14, 0.42, sun_dir.y));

    float cos_th = dot(rd, light_dir);
    // 3 oktavlı çoklu-saçılım faz fonksiyonları (çift loblu HG + izotropik iç parıltı)
    float phase_ms0 = min(dual_lobe_hg(cos_th, 0.76, -0.24, 0.28), 1.45);
    float phase_ms1 = dual_lobe_hg(cos_th, 0.42, -0.12, 0.34);
    const float phase_ms2 = 0.079577;
    float cloud_phase = phase_ms0;
    float powder_angle = smoothstep(-0.35, 0.75, cos_th);
    float overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);
    float lightning = scene.wind_params.w;

    // Ultra bulut paleti: sıcak kremsi/şeftali güneşli sırtlar + yumuşak lavanta-mavi gölgeli vadiler
    vec3 sun_warm = mix(
        vec3(0.034, 0.056, 0.125),
        mix(vec3(1.42, 1.28, 1.10), vec3(1.52, 0.72, 0.38), sunset_t),
        day_t
    ) * (1.0 - overcast * 0.48);
    vec3 sky_top = mix(
        vec3(0.010, 0.016, 0.042),
        mix(vec3(0.76, 0.88, 1.02), vec3(0.92, 0.58, 0.56), sunset_t),
        day_t
    );
    vec3 shadow_cool = mix(
        vec3(0.004, 0.007, 0.020),
        mix(vec3(0.28, 0.36, 0.58), vec3(0.28, 0.22, 0.44), sunset_t),
        day_t
    );
    vec3 ms_tint = mix(vec3(1.0), mix(vec3(1.04, 0.96, 0.90), vec3(1.18, 0.76, 0.58), sunset_t), 0.65);
    sky_top = mix(sky_top, shadow_cool * 0.82, overcast * 0.54);
    shadow_cool *= (1.0 - overcast * 0.38);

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
        vec3 storm_sky = mix(vec3(0.016, 0.022, 0.036), vec3(0.11, 0.13, 0.17), day_t);
        sky_hor_exact = mix(sky_hor_exact, storm_sky * atmo_vis, precip_oc * 0.64);
    }
    if (lightning > 0.001) {
        sky_hor_exact += vec3(0.55, 0.72, 1.0) * lightning * 0.95 * atmo_vis;
    }

    // 2. Çift 3B Küresel Bulut Kabuğu:
    //    - Alt Katman: pc.params.yz (varsayılan 335..520 m) kümülüs / stratokümülüs
    //    - Orta Katman: 820..1,150 m altokümülüs / örs bulutları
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

    // Yakından uzağa (front-to-back) sıralı 2 kabuk — güneşe göre yönlü ışık + öz-gölgeleme!
    bool mid_first = (hit_mid && (!hit_lo || t0_mid < t0_lo));
    for (int pass = 0; pass < 2; ++pass) {
        if (transmittance < 0.02) {
            break;
        }
        bool do_mid = (pass == 0) ? mid_first : !mid_first;
        if (do_mid) {
            if (!hit_mid || mode <= 1) continue;
            float march_len = min(t1_mid - t0_mid, 6800.0);
            int steps = (mode >= 2) ? 8 : 6;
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
                float sph_alt = length(vec3(rel_xz.x, PLANET_R + pos_raw.y, rel_xz.y)) - PLANET_R;
                vec3 pos = vec3(pos_raw.x, sph_alt, pos_raw.z);
                float dens = sample_mid_cloud_density(pos, MID_MIN_Y, MID_MAX_Y, time);
                if (dens > 0.004) {
                    float occ_near = sample_mid_cloud_density(pos + light_dir * 45.0, MID_MIN_Y, MID_MAX_Y, time);
                    float occ_far = sample_mid_cloud_density(pos + light_dir * 165.0, MID_MIN_Y, MID_MAX_Y, time);
                    float sun_occ = occ_near * 0.85 + occ_far * 1.15;
                    float sun_face = clamp((dens - occ_near) * 2.2 + 0.38, 0.0, 1.0);
                    float beer0 = exp(-sun_occ * 1.85);
                    float beer1 = exp(-sun_occ * 0.65);
                    float light_energy = clamp(beer0 * 0.68 + beer1 * 0.32, 0.0, 1.0);
                    float h_frac = clamp((pos.y - MID_MIN_Y) / (MID_MAX_Y - MID_MIN_Y), 0.0, 1.0);
                    vec3 direct = sun_warm * (vec3(beer0 * (0.55 + 1.85 * phase_ms0) * mix(0.65, 1.24, sun_face))
                                + ms_tint * (beer1 * (0.48 + 1.15 * phase_ms1) * 0.55));
                    vec3 amb = mix(shadow_cool * 0.52, sky_top * 1.02, clamp(light_energy * 1.1, 0.0, 1.0) * pow(h_frac, 0.58));
                    vec3 scatter = (direct + amb) * 0.78;
                    scatter += vec3(0.62, 0.78, 1.05) * lightning * (0.28 + 0.55 * (1.0 - h_frac));
                    float dist_fade = exp(-t * 0.00010);
                    scatter = mix(sky_hor_exact, scatter, dist_fade);
                    float near_fade = smoothstep(4.0, 36.0, t);
                    float far_fade = (1.0 - smoothstep(14500.0, 22500.0, t)) * smoothstep(0.0, 0.035, max(rd.y, 0.0) + 0.014);
                    float step_ext = dens * near_fade * far_fade * dt * 0.012;
                    float step_trans = exp(-step_ext);
                    accum_light += transmittance * scatter * (1.0 - step_trans);
                    transmittance *= step_trans;
                }
            }
        } else {
            if (!hit_lo) continue;
            float march_len = min(t1_lo - t0_lo, 2800.0);
            int max_steps = (mode >= 2) ? 42 : 24;
            int steps = max(18, int(ceil(float(max_steps) * clamp(march_len / 1450.0, 0.58, 1.0))));
            float base_dt = march_len / float(steps);
            bool fine_det = (mode >= 2);
            float t_curr = t0_lo;
            float t_limit = min(t_scene, t0_lo + march_len);
            int empty_streak = 0;
            for (int i = 0; i < steps; ++i) {
                if (transmittance < 0.02 || t_curr >= t_limit) break;
                // Ucuz boşluk atlama (empty-space skipping): 2+ boş adımdan sonra 2x adım at
                float stride = (empty_streak >= 2) ? 2.0 : 1.0;
                float step_len = base_dt * stride;
                float t_end = min(t_curr + step_len, t_limit);
                float dt = max(t_end - t_curr, 0.25);
                float t = t_curr + dither * dt;

                vec3 pos_raw = cam_pos + rd * t;
                vec2 rel_xz = pos_raw.xz - cam_pos.xz;
                float sph_alt = length(vec3(rel_xz.x, PLANET_R + pos_raw.y, rel_xz.y)) - PLANET_R;
                vec3 pos = vec3(pos_raw.x, sph_alt, pos_raw.z);
                float dens = sample_cloud_density(pos, min_y, max_y, time, coverage, overcast, fine_det && (stride < 1.5));
                if (dens <= 0.004) {
                    empty_streak++;
                    t_curr += step_len;
                    continue;
                }
                if (stride > 1.5) {
                    // Kaba adımda buluta girildi: yarım adım geri sar ve ince 1x adımla pürüzsüz işle
                    t_curr = max(t0_lo, t_curr - base_dt * 0.5);
                    empty_streak = 0;
                    continue;
                }
                empty_streak = 0;

                float occ_near = sample_cloud_occ(pos + light_dir * 22.0, min_y, max_y, time, coverage, overcast, true);
                float occ_far = (transmittance > 0.14)
                    ? sample_cloud_occ(pos + light_dir * 140.0, min_y, max_y, time, coverage, overcast, false)
                    : occ_near;
                float sun_occ = occ_near * 1.10 + occ_far * 1.55;

                // Güneşe dönük lob yüzeyi + 3-oktavlı çoklu-saçılım + Beer-Powder kenar parıltısı
                float sun_face = clamp((dens - occ_near) * 2.5 + 0.38, 0.0, 1.0);
                float ext_scale = 2.15 + overcast * 0.50;
                float beer0 = exp(-sun_occ * ext_scale);
                float beer1 = exp(-sun_occ * ext_scale * 0.42);
                float beer2 = exp(-sun_occ * ext_scale * 0.16);
                float powder_raw = 1.0 - 0.74 * exp(-dens * 4.8 - sun_occ * 1.15);
                float powder = mix(mix(0.86, 1.18, sun_face), mix(0.55, 1.55, powder_raw), powder_angle);

                float e0 = beer0 * (0.45 + 3.10 * phase_ms0) * powder * mix(0.62, 1.28, sun_face);
                float e1 = beer1 * (0.55 + 1.85 * phase_ms1) * 0.62;
                float e2 = beer2 * (0.65 + 1.20 * phase_ms2) * 0.34;
                vec3 direct = sun_warm * (vec3(e0) + ms_tint * (e1 + e2));

                float h_frac = clamp((pos.y - min_y) / max(max_y - min_y, 1.0), 0.0, 1.0);
                float light_energy = clamp(beer0 * 0.65 + beer1 * 0.35, 0.0, 1.0);
                vec3 valley_col = mix(shadow_cool * 0.48, shadow_cool * 0.72, smoothstep(0.0, 0.45, h_frac));
                vec3 anvil_base = mix(shadow_cool * 0.28, shadow_cool * 0.44, h_frac);
                vec3 sky_lit = mix(shadow_cool * 0.66, sky_top * 1.04, pow(h_frac, 0.62));
                float amb_lit = mix(0.32, 1.0, light_energy);
                vec3 amb = mix(mix(valley_col, anvil_base, overcast), sky_lit, amb_lit * pow(h_frac, 0.48));
                // Gün doğumu/batımında bulut alt yüzeylerinde sıcak şeftali sekme parıltısı
                amb += sun_warm * (0.065 * sunset_t * (1.0 - h_frac) * (0.4 + 0.6 * beer2));

                vec3 scatter = (direct + amb) * 0.78;
                scatter += vec3(0.62, 0.78, 1.05) * lightning * (0.28 + 0.55 * (1.0 - h_frac));

                float dist_fade = exp(-t * 0.00012);
                scatter = mix(sky_hor_exact, scatter, dist_fade);

                float near_fade = smoothstep(3.0, 18.0, t);
                // Dağ sırtlarına değen bulut denizinde keskin kesişim çizgisini önleyen yumuşak temas geçişi
                float contact_fade = smoothstep(0.0, 24.0, t_scene - t);
                float far_fade = (1.0 - smoothstep(13500.0, 22500.0, t)) * smoothstep(0.0, 0.035, max(rd.y, 0.0) + 0.014);
                float step_ext = min(dens * near_fade * contact_fade * far_fade * dt * 0.020, 0.72);
                float step_trans = exp(-step_ext);
                accum_light += transmittance * scatter * (1.0 - step_trans);
                transmittance *= step_trans;
                t_curr += step_len;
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
                float vis_cld = sample_cloud_shadow_at(up, light_dir, time, min_y, max_y, coverage);
                float depth_atten = exp(-depth_below * 0.052);
                vec3 beam_tint = mix(vec3(0.32, 0.78, 0.80), vec3(0.08, 0.42, 0.72), clamp(depth_below / 28.0, 0.0, 1.0));
                uw_accum += beam_tint * (0.04 + 1.85 * beam_focus) * vis_csm * vis_cld * depth_atten * u_dt;
            }
            float sun_vis = smoothstep(0.04, 0.16, light_dir.y);
            float day_boost = is_day ? 1.0 : 0.22;
            god_rays = (uw_accum / 56.0) * uw_phase * sun_vis * day_boost * sub_t;
            god_rays = clamp(god_rays, vec3(0.0), vec3(0.34));
        }
    } else if (is_day && mode >= 3) {
        // Yalnızca gündüz ve çok dar yumuşak üstel koni (gece ay etrafında dairesel halka/şerit oluşmaz!)
        float shaft_end = min(t_scene, 2400.0);
        float sun_cone = pow(max(cos_th, 0.0), 4.5);
        if (shaft_end > 8.0 && light_dir.y > 0.08 && sun_cone > 0.01) {
            int ray_steps = 5;
            float r_dt = (shaft_end - 6.0) / float(ray_steps);
            float shaft_phase = sun_cone * (0.20 + hg_phase(cos_th, 0.72) * 1.65);
            float shaft_accum = 0.0;
            for (int i = 0; i < ray_steps; ++i) {
                float rt = 6.0 + (float(i) + dither) * r_dt;
                vec3 rp = cam_pos + rd * rt;
                float vis_terrain = (scene.shadow_params.z > 0.5 && rt < scene.shadow_params.y)
                    ? sample_csm_visibility(rd * rt, rt)
                    : 1.0;
                float vis_cloud = sample_cloud_shadow_at(rp, light_dir, time, min_y, max_y, coverage);
                // Yalnızca bulut boşluklarından geçen güneş ışını sütunu belirgin parlar
                float beam_contrast = smoothstep(0.22, 0.92, vis_cloud);
                float alt_density = exp(-max(rp.y - 80.0, 0.0) * 0.00095);
                shaft_accum += vis_terrain * beam_contrast * alt_density * r_dt;
            }
            float shaft_vis = smoothstep(0.04, 0.14, light_dir.y);
            float shaft_strength = (shaft_accum / 520.0) * shaft_phase * (is_day ? 1.15 : 0.08) * shaft_vis;
            shaft_strength *= (1.0 - overcast * 0.42);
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
