// Ortak Kuzey/Alp atmosfer ve aurora fonksiyonları (sky_hud.frag & voxel_mesh.frag paylaşır)
#ifndef MIRUGENG_COMMON_ATMO_GLSL
#define MIRUGENG_COMMON_ATMO_GLSL

float atmo_hash21(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

float atmo_noise2(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    float a = atmo_hash21(i);
    float b = atmo_hash21(i + vec2(1.0, 0.0));
    float c = atmo_hash21(i + vec2(0.0, 1.0));
    float d = atmo_hash21(i + vec2(1.0, 1.0));
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

// Nordik Aurora Borealis: kuzeyde (-Z) yüksekte, yavaşça dalgalanan, saydam zümrüt-turkuaz -> mor-mavi şerit
vec3 aurora_ribbon(vec3 rd, float time) {
    if (rd.y < 0.04) {
        return vec3(0.0);
    }
    float t = 1.0 / (rd.y + 0.18);
    vec2 q = rd.xz * t;
    float wave = sin(q.x * 0.55 + time * 0.07) * 0.55 + sin(q.x * 1.30 - time * 0.11) * 0.22
               + (atmo_noise2(vec2(q.x * 0.35 + time * 0.03, 1.7)) - 0.5) * 0.9;
    float d = q.y + 2.3 + wave;
    float band = exp(-d * d * 0.85);
    float rays = 0.55 + 0.45 * atmo_noise2(vec2(q.x * 3.4 + time * 0.05, d * 0.7));
    float h_t = clamp(d * 0.5 + 0.5, 0.0, 1.0);
    vec3 col = mix(vec3(0.10, 0.95, 0.62), vec3(0.12, 0.62, 0.85), smoothstep(0.0, 0.55, h_t));
    col = mix(col, vec3(0.45, 0.38, 0.95), smoothstep(0.55, 1.0, h_t));
    float fade = smoothstep(0.04, 0.30, rd.y) * (1.0 - smoothstep(0.78, 1.0, rd.y));
    float pulse = 0.82 + 0.18 * sin(time * 0.23 + q.x * 0.4);
    return col * band * rays * fade * pulse * 0.075;
}

// Fiziksel Rayleigh + Mie atmosfer saçılımı (lineer HDR çıkış; sky.frag & water_mesh.frag paylaşır)
vec3 compute_rayleigh_mie_sky(
    vec3 rd,
    vec3 sun_dir,
    vec3 fog_lin,
    float day_t,
    float sunset_t,
    float twilight_t,
    float atmo_vis,
    float precip_overcast,
    float lightning
) {
    const vec3 TAU_R = vec3(0.055, 0.130, 0.310);
    const float TAU_M = 0.042;
    const float G_MIE = 0.76;

    float up_t = clamp(rd.y, 0.0, 1.0);
    float cos_v = max(rd.y, 0.0);
    float air_view = 1.0 / (cos_v + 0.068);
    float air_sun = 1.0 / (max(sun_dir.y, 0.0) + 0.068);

    vec3 ext_total = TAU_R + vec3(TAU_M);
    float sun_below_att = exp(-max(-sun_dir.y, 0.0) * 14.0);
    vec3 T_sun = exp(-ext_total * air_sun) * sun_below_att;
    vec3 T_view = exp(-ext_total * air_view * 0.85);

    float mu = dot(rd, sun_dir);
    float phase_R = 0.059683 * (1.0 + mu * mu);
    float g2 = G_MIE * G_MIE;
    float phase_M = (1.0 - g2) / (4.0 * 3.14159265 * pow(max(1.0 + g2 - 2.0 * G_MIE * mu, 0.001), 1.5));
    phase_M = min(phase_M, 0.95);

    vec3 scatter_coeff = (TAU_R * phase_R + vec3(TAU_M * phase_M)) / ext_total;
    vec3 single_scatter = 20.0 * T_sun * (1.0 - T_view) * scatter_coeff;

    vec3 multi_day = mix(vec3(0.18, 0.34, 0.56), vec3(0.032, 0.105, 0.34), pow(up_t, 0.55));
    vec3 multi_twilight = mix(vec3(0.11, 0.06, 0.14), vec3(0.012, 0.022, 0.065), pow(up_t, 0.45));
    vec3 multi_night = mix(vec3(0.004, 0.008, 0.020), vec3(0.0018, 0.0038, 0.011), pow(up_t, 0.55));

    vec3 sky_multi = mix(multi_night, multi_day, day_t);
    sky_multi = mix(sky_multi, multi_twilight, twilight_t * 0.72);

    float anti_sun = smoothstep(0.25, -0.55, mu);
    float venus_band = exp(-pow((up_t - 0.08) / 0.09, 2.0)) * anti_sun * twilight_t;
    float earth_shadow = (1.0 - smoothstep(0.0, 0.055, up_t)) * anti_sun * twilight_t;
    vec3 atmo = (single_scatter + sky_multi);
    atmo += vec3(0.32, 0.14, 0.24) * venus_band * 0.55;
    atmo = mix(atmo, vec3(0.014, 0.020, 0.048), earth_shadow * 0.55);

    float hor_blend = pow(1.0 - up_t, 6.0) * mix(0.28, 0.45, day_t);
    atmo = mix(atmo, fog_lin * mix(1.0, 0.85, sunset_t), hor_blend) * atmo_vis;

    if (rd.y < 0.0) {
        vec3 ground_fog = mix(vec3(0.0015, 0.003, 0.008), fog_lin * 0.42, day_t * atmo_vis);
        vec3 hor_col = mix(atmo, fog_lin * atmo_vis, 0.35);
        atmo = mix(hor_col * 0.88, ground_fog, clamp(-rd.y * 2.5, 0.0, 1.0));
    }
    if (precip_overcast > 0.01) {
        vec3 storm_sky = mix(vec3(0.006, 0.009, 0.015), vec3(0.11, 0.13, 0.17), day_t);
        atmo = mix(atmo, storm_sky * atmo_vis, precip_overcast * 0.72);
    }
    if (lightning > 0.001) {
        atmo += vec3(0.55, 0.72, 1.0) * lightning * 0.95 * atmo_vis;
    }
    return max(atmo, vec3(0.0));
}

#endif
