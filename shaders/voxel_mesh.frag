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
layout(location = 9) flat in uint v_chunk_hash;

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
    vec4 point_light_meta;  // x: active dynamic point light count (0..32)
    vec4 point_lights_pos_rad[32]; // xyz: cam-relative pos, w: radius (m)
    vec4 point_lights_col_int[32]; // rgb: linear color, w: intensity
    vec4 point_lights_occ_a[32];   // xyz: (+X, +Y, +Z) blocker dist, w: -X
    vec4 point_lights_occ_b[32];   // x: -Y blocker dist, y: -Z blocker dist
    vec4 cloud_params;             // x: mode, y: min_y, z: max_y, w: coverage
} scene;

layout(set = 0, binding = 2) uniform sampler2DArrayShadow shadow_map;
#if WATER_PASS == 1
layout(set = 0, binding = 3) uniform sampler2D depth_tex;
layout(set = 0, binding = 7) uniform sampler2D scene_color_tex;
#endif
layout(set = 0, binding = 6) uniform sampler2DArray block_textures;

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

vec2 hash22(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * vec3(0.1031, 0.1030, 0.0973));
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.xx + p3.yz) * p3.zy);
}

float voronoi_caustic_layer(vec2 p, float t) {
    vec2 cell = floor(p);
    vec2 f = fract(p);
    float md = 8.0;
    for (int j = -1; j <= 1; ++j) {
        for (int i = -1; i <= 1; ++i) {
            vec2 g = vec2(float(i), float(j));
            vec2 o = hash22(cell + g);
            o = 0.5 + 0.42 * sin(t + 6.2831853 * o);
            vec2 r = g + o - f;
            md = min(md, dot(r, r));
        }
    }
    return sqrt(md);
}

// Çift katmanlı Voronoi + girişim su altı kostik ağı (kromatik ayrışma için 2 kanal döndürür)
vec2 dual_voronoi_caustics(vec2 uv, float t) {
    vec2 uv1 = uv * 0.58 + vec2(t * 0.18, -t * 0.12);
    vec2 uv2 = mat2(0.80, -0.60, 0.60, 0.80) * (uv * 0.84) + vec2(-t * 0.15, t * 0.21);
    float c1 = voronoi_caustic_layer(uv1, t * 1.15);
    float c2 = voronoi_caustic_layer(uv2, t * 1.38 + 2.35);
    float web_a = mix(min(c1, c2) * 1.42, (c1 + c2) * 0.56, 0.45);
    float web_b = mix(min(c1, c2) * 1.32, (c1 * 0.45 + c2 * 0.65), 0.52);
    return vec2(
        pow(clamp(web_a * 1.38, 0.0, 1.0), 2.55),
        pow(clamp(web_b * 1.36, 0.0, 1.0), 2.75)
    );
}

// Bulut katmanının arazi ve su yüzeyine düşürdüğü hareketli gölge (volumetric_clouds.frag ile %100 senkron)
float compute_cloud_shadow(vec3 world_pos, vec3 light_dir, float time) {
    if (scene.cloud_params.x < 0.5) {
        return 1.0;
    }
    float cloud_mid_y = 0.5 * (scene.cloud_params.y + scene.cloud_params.z);
    float fade_lo = max(scene.cloud_params.y + 15.0, 180.0);
    float fade_hi = scene.cloud_params.z + 40.0;
    float height_fade = smoothstep(fade_hi, fade_lo, world_pos.y);
    if (height_fade <= 0.001) {
        return 1.0;
    }
    float t_up = max(cloud_mid_y - world_pos.y, 0.0) / max(light_dir.y, 0.14);
    const vec2 wind_vel = vec2(22.0, 10.0);
    vec2 hit_xz = world_pos.xz + light_dir.xz * t_up + wind_vel * time;
    vec2 w = vec2(
        noise2(hit_xz * 0.00145 + vec2(5.2, -3.7)) - 0.5,
        noise2(hit_xz * 0.00145 + vec2(-8.1, 6.4)) - 0.5
    ) * 145.0;
    vec2 p = hit_xz + w;
    float n0 = noise2(p * 0.00195);
    float n1 = noise2(p * 0.00440 + vec2(17.3, -9.1));
    float n2 = noise2(p * 0.00960 + vec2(-5.4, 23.7));
    float macro = n0 * 0.54 + n1 * 0.30 + n2 * 0.16;
    float overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);
    float eff_cov = clamp(scene.cloud_params.w + overcast * 0.16, 0.05, 0.96);
    float th = (1.0 - eff_cov * 0.82) - overcast * 0.12;
    float cover = smoothstep(th - 0.04, th + 0.20, macro) * height_fade;
    // Belirgin parçalı bulut gölgesi (dağ yamaçları ve ormanda güneş ışığını yumuşak kenarla %76 kısar)
    return mix(1.0, 0.24, cover);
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

float ggx_spec(vec3 N, vec3 V, vec3 L, float rough, float F0) {
    vec3 H = normalize(L + V);
    float ndh = max(dot(N, H), 0.0);
    float ndv = max(dot(N, V), 1e-4);
    float ndl = max(dot(N, L), 0.0);
    float vdh = max(dot(V, H), 0.0);
    float a = rough * rough;
    float a2 = max(a * a, 0.0004);
    float d_den = ndh * ndh * (a2 - 1.0) + 1.0;
    float D = a2 / (3.14159265 * d_den * d_den);
    float k = (rough + 1.0);
    k = (k * k) * 0.125;
    float G = (ndv / (ndv * (1.0 - k) + k)) * (ndl / (ndl * (1.0 - k) + k));
    float F = F0 + (1.0 - F0) * pow(1.0 - vdh, 5.0);
    return (D * G * F) / max(4.0 * ndv * ndl, 0.001);
}

// 5-ornekli piksel-basi dondurulmus donanim PCF (su icin 1-tap hizli yol; egim ve LOD duyarli sikilastirilmis bias)
// Nordik Aurora Borealis: kuzeyde (-Z) yüksekte, yavaşça dalgalanan, saydam zümrüt-turkuaz -> mor-mavi şerit
vec3 water_aurora_ribbon(vec3 rd, float time) {
    if (rd.y < 0.04) {
        return vec3(0.0);
    }
    float t = 1.0 / (rd.y + 0.18);
    vec2 q = rd.xz * t;
    float wave = sin(q.x * 0.55 + time * 0.07) * 0.55 + sin(q.x * 1.30 - time * 0.11) * 0.22
               + (noise2(vec2(q.x * 0.35 + time * 0.03, 1.7)) - 0.5) * 0.9;
    float d = q.y + 2.3 + wave;
    float band = exp(-d * d * 0.85);
    float rays = 0.55 + 0.45 * noise2(vec2(q.x * 3.4 + time * 0.05, d * 0.7));
    float h_t = clamp(d * 0.5 + 0.5, 0.0, 1.0);
    vec3 col = mix(vec3(0.10, 0.95, 0.62), vec3(0.12, 0.62, 0.85), smoothstep(0.0, 0.55, h_t));
    col = mix(col, vec3(0.45, 0.38, 0.95), smoothstep(0.55, 1.0, h_t));
    float fade = smoothstep(0.04, 0.30, rd.y) * (1.0 - smoothstep(0.78, 1.0, rd.y));
    float pulse = 0.82 + 0.18 * sin(time * 0.23 + q.x * 0.4);
    return col * band * rays * fade * pulse * 0.075;
}

float sample_cascade_pcf(int ci, vec3 world_pos, vec3 normal, vec3 light_dir, float ndotl, bool fast_water) {
    float sun_slope = clamp(1.0 - max(dot(normal, light_dir), 0.0), 0.0, 1.0);
    float cascade_span = (ci == 0) ? max(scene.shadow_params.x * 2.0, 64.0) : max(scene.shadow_params.y * 2.0, 256.0);
    float texel_world = cascade_span * scene.shadow_params.w;
    float vox_bias = min(v_voxel_m * 0.34, (ci == 0) ? 0.18 : 0.54);
    float n_bias = max(texel_world * 1.05, vox_bias) * (0.68 + 1.10 * sun_slope);
    vec3 p_bias = world_pos + normal * n_bias + light_dir * (n_bias * 0.28);
    vec4 ls = scene.light_vp[ci] * vec4(p_bias, 1.0);
    vec3 proj = ls.xyz / ls.w;
    vec2 uv = proj.xy * 0.5 + 0.5;
    float d_bias = ((ci == 0) ? 0.00028 : 0.00078) * (1.0 + 1.75 * sun_slope) + min(v_voxel_m, 2.0) * 0.00026;
    float depth = proj.z - d_bias;
    if (uv.x <= 0.002 || uv.x >= 0.998 || uv.y <= 0.002 || uv.y >= 0.998 || depth <= 0.0 || depth >= 1.0) {
        return 1.0;
    }

    if (fast_water) {
        return texture(shadow_map, vec4(uv, float(ci), depth));
    }

    // Yumuşak ve titreşimsiz donanım PCF: Cascade 0'da 3x3 (9-tap) geniş tent, Cascade 1'de 2x2 kutu
    float texel = scene.shadow_params.w * ((ci == 0) ? 1.35 : 1.45);
    if (ci == 1) {
        vec2 o = vec2(texel * 0.5);
        float s = texture(shadow_map, vec4(uv + vec2(-o.x, -o.y), 1.0, depth))
                + texture(shadow_map, vec4(uv + vec2( o.x, -o.y), 1.0, depth))
                + texture(shadow_map, vec4(uv + vec2(-o.x,  o.y), 1.0, depth))
                + texture(shadow_map, vec4(uv + vec2( o.x,  o.y), 1.0, depth));
        return s * 0.25;
    }
    float sum = 0.0;
    sum += texture(shadow_map, vec4(uv + vec2(-texel, -texel), 0.0, depth)) * 1.0;
    sum += texture(shadow_map, vec4(uv + vec2(   0.0, -texel), 0.0, depth)) * 2.0;
    sum += texture(shadow_map, vec4(uv + vec2( texel, -texel), 0.0, depth)) * 1.0;
    sum += texture(shadow_map, vec4(uv + vec2(-texel,    0.0), 0.0, depth)) * 2.0;
    sum += texture(shadow_map, vec4(uv,                        0.0, depth)) * 4.0;
    sum += texture(shadow_map, vec4(uv + vec2( texel,    0.0), 0.0, depth)) * 2.0;
    sum += texture(shadow_map, vec4(uv + vec2(-texel,  texel), 0.0, depth)) * 1.0;
    sum += texture(shadow_map, vec4(uv + vec2(   0.0,  texel), 0.0, depth)) * 2.0;
    sum += texture(shadow_map, vec4(uv + vec2( texel,  texel), 0.0, depth)) * 1.0;
    return sum * (1.0 / 16.0);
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

int block_tex_layer(uint mat_id, vec3 n) {
    bool top = n.y > 0.5;
    bool bot = n.y < -0.5;
    if (mat_id == 1u || mat_id == 11u) {
        return top ? 0 : (bot ? 2 : 1);
    }
    if (mat_id == 2u) return 2;
    if (mat_id == 3u) return 3;
    if (mat_id == 4u) return 4;
    if (mat_id == 5u) return 5;
    if (mat_id == 6u) return (top || bot) ? 7 : 6;
    if (mat_id == 7u) return 8;
    if (mat_id == 8u) return 9;
    if (mat_id == 10u) return 10;
    if (mat_id == 16u) return top ? 30 : (bot ? 2 : 1);
    if (mat_id == 17u) return 11;
    if (mat_id == 18u) return 12;
    if (mat_id == 19u) return (top || bot) ? 7 : 13;
    if (mat_id == 20u) return 14;
    if (mat_id == 21u) return 15;
    if (mat_id == 22u) return 16;
    if (mat_id == 23u) return 17;
    if (mat_id == 24u) return 18;
    if (mat_id == 25u) return top ? 19 : (bot ? 2 : 20);
    if (mat_id == 26u) return top ? 21 : (bot ? 2 : 22);
    if (mat_id == 27u) return 23;
    if (mat_id == 28u) return top ? 24 : (bot ? 2 : 25);
    if (mat_id == 29u) return 26;
    if (mat_id == 30u) return (top || bot) ? 28 : 27;
    if (mat_id == 31u || mat_id == 32u) return 29;
    if (mat_id == 33u) return 14;
    if (mat_id >= 12u && mat_id <= 15u) return 31;
    return 3;
}

#if WATER_PASS == 1
// sky_hud.frag::compute_rayleigh_mie_sky ile birebir aynı atmosfer modeli -> sonsuz okyanus birleşiminde 0 dikiş!
vec3 compute_ocean_sky_exact(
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
    phase_M = min(phase_M, 2.4);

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

void main() {
    // F2 Greedy Meshing Tel Kafesi (Referans Gorsel 2): eksen renkli net cizgiler!
    if (scene.screen_hud_params.w > 0.5) {
        vec3 axis_col = abs(v_normal.y) > 0.5
            ? vec3(0.18, 0.65, 1.0)
            : (abs(v_normal.x) > 0.5 ? vec3(1.0, 0.32, 0.18) : vec3(0.22, 0.96, 0.42));
        out_color = vec4(axis_col, 1.0);
        return;
    }

    vec3 cam_pos = scene.cam_pos_time.xyz;
    vec3 v_world_pos = v_rel_pos + cam_pos;
    float horiz_d = length(v_rel_pos.xz);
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
    bool is_foliage = (v_flags & 4u) != 0u;
    bool is_smooth = (v_flags & 8u) != 0u;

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

    float detail_near = exp(-dist * 0.016);
    bool do_detail_noise = (!is_water && !is_emissive && detail_near > 0.015);

    float n_macro = 0.5;
    if (!is_water && !is_emissive) {
        n_macro = noise2(v_world_pos.xz * 0.18 + vec2(v_world_pos.y * 0.073, -v_world_pos.y * 0.059));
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
    bool is_leaf_mat = is_foliage || (mat_id == 7u || mat_id == 12u || mat_id == 13u || mat_id == 14u || mat_id == 20u || mat_id == 21u || mat_id == 23u || mat_id == 30u || mat_id == 33u);
    bool is_rock_mat = (mat_id == 3u || mat_id == 4u || mat_id == 22u || mat_id == 29u);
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
            float sea_wet = smoothstep(67.2, 64.1, v_world_pos.y);
            float wetness = (mat_id == 18u) ? max(sea_wet, 0.72) : sea_wet;
            tex_col *= (0.94 + 0.12 * v_rnd);
            tex_col *= mix(1.0, 0.72, wetness);
            wet_spec = wetness * 0.58;
        } else if (is_sand_mat) {
            float wetness = smoothstep(66.5, 64.1, v_world_pos.y);
            // Rüzgarlı çöl kumulu dalgaları + 12.5 cm kum tanesi kırılımı + dalga türevinden normal bükme
            float ripple_phase = v_world_pos.x * 0.55 + v_world_pos.z * 0.35 + n_macro * 4.0;
            float ripple = sin(ripple_phase) * 0.5 + 0.5;
            float ripple_d = cos(ripple_phase) * 0.085 * detail_near * smoothstep(0.45, 0.85, n.y);
            bump_x += ripple_d * 0.84;
            bump_z += ripple_d * 0.54;
            tex_col *= (0.92 + 0.10 * ripple + (v_rnd - 0.5) * 0.09);
            tex_col *= mix(1.0, 0.68, wetness);
            wet_spec = wetness * 0.42;
            if (do_detail_noise && wetness < 0.5) {
                float sand_glint = vnoise3(mod(v_world_pos, 64.0) * 28.0 + view_dir * 1.8);
                sparkle = max(sparkle, smoothstep(0.88, 0.97, sand_glint) * detail_near * (1.0 - wetness * 2.0) * 0.28);
            }
        } else if (is_snow_mat) {
            // Okunaklı Alp karı: güneşte patlamayan dengeli beyaz + rüzgar sürüklenme yamaları + belirgin voksel ton kırılımı
            vec2 sp = v_world_pos.xz;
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
            vec2 gp = v_world_pos.xz;
            float macro_g = noise2(gp * 0.048) * 0.62 + noise2(gp * 0.16) * 0.38;
            float soil_n = noise2(gp * 0.11 + vec2(17.3, -9.1)) * 0.58
                         + noise2(gp * 0.36 - vec2(4.7, 13.2)) * 0.42;
            vec3 meadow_deep = tex_col * vec3(0.70, 0.78, 0.68);
            vec3 meadow_warm = tex_col * vec3(1.18, 1.02, 0.66);
            tex_col = mix(meadow_deep, tex_col, smoothstep(0.24, 0.70, macro_g));
            tex_col = mix(tex_col, meadow_warm, smoothstep(0.60, 0.90, macro_g) * 0.48);
            // Orman tabanında doğal kahverengi çam iğnesi / nemli toprak yamaları (düz yeşil halı hissini kırar!)
            float dirt_mask = smoothstep(0.65, 0.84, soil_n + (v_rnd - 0.5) * 0.12) * smoothstep(0.50, 0.85, n.y);
            vec3 forest_soil = mix(vec3(0.22, 0.15, 0.09), vec3(0.32, 0.22, 0.13), v_rnd);
            tex_col = mix(tex_col, forest_soil, dirt_mask * 0.52);
            // Güçlü, okunaklı 6.25 cm voksel küp ton & renk kırılımı (Lay of the Land dokunsallığı!)
            float v_hue = fract(v_rnd * 7.31);
            vec3 vox_tint = mix(vec3(0.90, 0.98, 0.96), vec3(1.10, 1.02, 0.86), v_hue);
            tex_col *= (0.82 + 0.36 * v_rnd) * vox_tint;
        } else if (is_dirt_mat) {
            float soil_g = noise2(v_world_pos.xz * 0.22 + vec2(5.2, -3.8)) * 0.65
                         + noise2(v_world_pos.xz * 0.75) * 0.35;
            tex_col *= (0.82 + 0.18 * soil_g + (v_rnd - 0.5) * 0.24);
        } else if (is_rock_mat) {
            // GORSEL_DIL: sıcak kumtaşı-bej / gri taş 12.5 cm küp kırılımı + yumuşak jeolojik bantlar
            float strata_warp = (n_macro - 0.5) * 1.9 + sin(v_world_pos.x * 0.042 + v_world_pos.z * 0.036) * 1.3;
            float strata_coord = v_world_pos.y * 0.44 + strata_warp;
            float strata_band = sin(strata_coord * 1.9) * 0.62 + sin(strata_coord * 4.7 + 1.3) * 0.38;
            vec2 cliff_uv = vec2(v_world_pos.x + v_world_pos.z * 0.82, v_world_pos.y);
            float grain_med = noise2(cliff_uv * 1.65 + vec2(3.7, -5.1)) - 0.5;
            float grain_fine = (noise2(cliff_uv * 5.8 + vec2(-11.3, 7.9)) - 0.5) * detail_near;
            float vox_w = is_smooth ? 0.0 : (1.0 - smoothstep(0.4, 1.5, v_voxel_m));

            float rock_luma = dot(tex_col, vec3(0.299, 0.587, 0.114));
            float dark_rock_lift = (1.0 - smoothstep(0.16, 0.34, rock_luma)) * steep_cliff;
            tex_col = mix(tex_col, max(tex_col, vec3(0.24, 0.24, 0.25)), dark_rock_lift * 0.70);

            vec3 warm_mineral = tex_col * vec3(1.07, 1.01, 0.92);
            vec3 cool_mineral = tex_col * vec3(0.93, 0.96, 1.03);
            tex_col = mix(cool_mineral, warm_mineral, clamp(0.5 + strata_band * 0.44 + (v_rnd - 0.5) * 0.32 * vox_w, 0.0, 1.0));
            float rock_var = steep_cliff * (strata_band * 0.09 + grain_med * 0.10 + grain_fine * 0.06 + (v_rnd - 0.5) * 0.20 * vox_w)
                           + (1.0 - steep_cliff) * (grain_med * 0.06 + (v_rnd - 0.5) * 0.18 * vox_w);
            tex_col *= (1.0 + rock_var);

            float strata_deriv = cos(strata_coord * 1.9) * 0.62 + cos(strata_coord * 4.7 + 1.3) * 0.38;
            float cliff_relief = steep_cliff * (0.35 + 0.65 * detail_near);
            rock_bump_y = (strata_deriv * 0.14 + grain_fine * 0.12) * cliff_relief;
            rock_bump_h = (grain_med * 0.14 + grain_fine * 0.16) * cliff_relief;
            mat_spec = 0.22 * detail_near;
            mat_rough = 0.62;
        } else {
            tex_col *= (0.94 + 0.12 * v_rnd);
            if (!is_wood_mat && !is_leaf_mat) {
                mat_spec = 0.18 * detail_near;
                mat_rough = 0.65;
            }
        }
        if (!is_snow_mat && !is_ice_mat) {
            // Dalgalı doğal ıslak kıyı kuşağı (64.0..65.15 m): su çizgisinde koyulaşmış ve parlak ıslak kaya/kum
            float wet_wave = (noise2(v_world_pos.xz * 0.55) - 0.5) * 0.32;
            float shore_wet = smoothstep(65.15 + wet_wave, 64.04, v_world_pos.y);
            float wet_darken = is_sand_mat ? 0.54 : (is_rock_mat ? 0.60 : 0.68);
            tex_col *= mix(1.0, wet_darken, shore_wet);
            wet_spec = max(wet_spec, shore_wet * (is_sand_mat ? 0.68 : (is_rock_mat ? 0.60 : 0.42)));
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

    float ndotl = max(dot(n_lit, light_dir), 0.0);
    float geom_ndotl = dot(n, light_dir);
    // Gercek 2-kademeli donanim golge haritasi (is_emissive icin bosuna CSM + bulut golgesi calismaz!)
    float csm_shadow = (!is_emissive && (is_water || geom_ndotl > 0.001))
        ? compute_csm_shadow(v_rel_pos, n, light_dir, ndotl, dist, is_water)
            * (is_water ? 1.0 : smoothstep(0.0, 0.07, geom_ndotl))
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
    float ao_lin = pow(clamp(v_ao, ao_floor, 1.0), ao_pow);
    float bevel_fade = (1.0 - smoothstep(10.0, 26.0, dist)) * (1.0 - smoothstep(0.18, 0.40, v_voxel_m));
    float bevel_edge = 0.0;
    if (bevel_fade > 0.01 && !is_water && !is_emissive) {
        vec3 fv = fract(v_tex_pos);
        vec3 ed = min(fv, 1.0 - fv);
        float min_e = abs(raw_n.y) > 0.5 ? min(ed.x, ed.z) : (abs(raw_n.x) > 0.5 ? min(ed.y, ed.z) : min(ed.x, ed.y));
        // İnce kenar pahı: üst/güneş gören kenarda hafif sıcak parıltı, gölgede ince mikro-derz derinliği
        bevel_edge = (1.0 - smoothstep(0.0, 0.13, min_e)) * bevel_fade;
        ao_lin *= mix(1.0, 0.82, bevel_edge * (1.0 - shadow * 0.55));
    }

    float cave_dark = smoothstep(2.0, 22.0, scene.planet_seed_params.w);
    active_int *= mix(1.0, 0.35, cave_dark);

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
            float vert_bounce_str = mix(0.26, 0.66, overcast) * mix(0.52, 1.0, sky_vis_amb) * rock_boost;
            ambient += vert_sky_col * steep_cliff * vert_bounce_str;
        }
        // Bulut altındaki ortam ışığını sert soğutmadan yumuşakça kısarak doğal bulut gölgesi ver
        vec3 cloud_shadow_tint = mix(vec3(0.92, 0.95, 1.04), vec3(1.0), cloud_shadow);
        ambient *= mix(0.84, 1.0, cloud_shadow) * mix(vec3(1.0), cloud_shadow_tint, day_t);
        // Yeraltında (mağara/tünel içi) gökyüzü ortam ışığını karart
        ambient *= mix(1.0, mix(0.04, 0.28, shadow), cave_dark);

        // Gece insan gozunun renk algisi (Purkinje): canli yesil/kirmizi gece serin mavi-griye doner
        float luma = dot(albedo, vec3(0.2126, 0.7152, 0.0722));
        vec3 night_albedo = mix(albedo, vec3(luma) * vec3(0.74, 0.86, 1.15), 0.62);
        vec3 eff_albedo = mix(night_albedo, albedo, day_t);
        if (is_underside) {
            eff_albedo = vec3(0.06, 0.055, 0.05);
        }

        // Yaprak/cimen icin renk-uyumlu isik gecirgenligi (subsurface scattering - gunes ve ay isigi arkadan vurunca!)
        float sss_view = pow(max(dot(-view_dir, light_dir), 0.0), 2.8);
        vec3 sss_tint = mix(vec3(0.36, 0.98, 0.26), eff_albedo * 1.45, 0.65);
        vec3 sss_glow = is_leaf_mat
            ? sss_tint * sss_view * (is_day ? 0.52 : 0.28) * max(shadow, 0.20)
            : vec3(0.0);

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
            lit += eff_albedo * light_col * (bevel_edge * shadow * active_int * 0.14 * max(n_lit.y, 0.25));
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
        // Tüm yüzlerde (yan/dik dahil) 3B faset & çatlak yapısı (dikey şeritlenme yok!)
        vec3 em_p = v_tex_pos * (is_warm_ember ? 3.2 : 4.2);
        float n3_e = (dist < 95.0)
            ? vnoise3(em_p + (is_warm_ember ? vec3(0.0, time * 0.12, 0.0) : vec3(0.0)))
            : noise2((abs(raw_n.y) > 0.5 ? v_tex_pos.xz : (abs(raw_n.x) > 0.5 ? v_tex_pos.zy : v_tex_pos.xy)) * 3.6);
        float facet_e = is_warm_ember
            ? smoothstep(0.42, 0.84, n3_e)
            : (0.72 + 0.52 * abs(n3_e * 2.0 - 1.0));
        // Koyu bazalt/kömür kabuk arasından sızan kızıl-turuncu kor (patlayan neon sarı bloom yok!)
        vec3 core_tint = is_warm_ember
            ? mix(vec3(0.06, 0.04, 0.04), vec3(0.96, 0.24, 0.03), facet_e)
            : (is_cold_ice ? mix(albedo, vec3(0.76, 0.95, 1.0), 0.45) : mix(albedo, vec3(1.0, 0.86, 0.52), 0.35));
        float em_gain = is_warm_ember
            ? (0.45 + 1.15 * facet_e + 0.28 * fres_e)
            : (1.15 + 0.55 * fres_e);
        lit = mix(albedo, core_tint, is_warm_ember ? 0.92 : (facet_e * 0.65)) * em_gain * pulse_t;
        if (!is_warm_ember && dist < 95.0) {
            // Kristal / buz çekirdeği için keskin 3B faset parıltısı
            vec3 fn_e = normalize(n + vec3(n3_e - 0.5, (facet_e - 0.85) * 0.6, 0.5 - n3_e) * 0.28);
            float crys_sp = ggx_spec(fn_e, view_dir, light_dir, 0.10, 0.06) * active_int;
            lit += light_col * crys_sp * 0.45;
        }
    } else if (is_water) {
        bool is_waterfall = abs(n.y) < 0.45;
        vec2 wp = v_world_pos.xz;
        vec2 wind_v = scene.wind_params.xy;
        float wind_spd = length(wind_v);
        vec2 wind_dir = (wind_spd > 0.05) ? (wind_v / wind_spd) : vec2(0.92, 0.39);
        vec2 wind_perp = vec2(-wind_dir.y, wind_dir.x);

        if (is_waterfall) {
            // Dikey şelale yüzeyi: hızlı aşağı akan çok katmanlı beyaz köpük şeritleri + üst dudak / alt sıçrama sisi
            float wf_u = (abs(n.x) > 0.5) ? v_world_pos.z : v_world_pos.x;
            float wf_y = v_world_pos.y;
            float wf_sway = sin(wf_y * 0.42 + time * 2.6) * 0.28;

            float st1 = noise2(vec2(wf_u * 1.35 + wf_sway * 0.5, wf_y * 0.26 + time * 4.4));
            float st2 = noise2(vec2(wf_u * 3.20 - wf_sway, wf_y * 0.54 + time * 8.2));
            float st3 = noise2(vec2(wf_u * 7.40 + wf_sway * 0.6, wf_y * 1.18 + time * 12.6));
            float wf_streaks = st1 * 0.44 + st2 * 0.36 + st3 * 0.20;
            float cascade_foam = smoothstep(0.34, 0.78, wf_streaks);

            // Alt havuza çarpma (plunge) ve kenar/üst dudak türbülansı
            float ao_plunge = clamp((0.96 - v_ao) * 2.8, 0.0, 1.0);
            float sea_plunge = 1.0 - smoothstep(63.8, 67.8, wf_y);
            float plunge_turb = noise2(vec2(wf_u * 2.4, wf_y * 1.6 + time * 5.8)) * 0.65
                              + noise2(vec2(wf_u * 5.8 - time * 1.2, wf_y * 3.4 + time * 9.5)) * 0.35;
            float plunge_mist = clamp(max(ao_plunge * 0.92, sea_plunge * 0.88) * (0.65 + 0.65 * plunge_turb), 0.0, 1.0);
            float lip_froth = smoothstep(0.56, 0.88, st2 * 0.55 + st3 * 0.45) * 0.55;
            float wf_foam = clamp(cascade_foam * 0.82 + plunge_mist * 0.85 + lip_froth * 0.35, 0.0, 1.0);

            // Akan su yüzeyi için dinamik normal dalgalanması (güneş pırıltısı + Fresnel)
            vec3 wf_tan = (abs(n.x) > 0.5) ? vec3(0.0, 0.0, 1.0) : vec3(1.0, 0.0, 0.0);
            float rip_u = (st2 - 0.5) * 0.24 + (st3 - 0.5) * 0.14;
            float rip_v = (st1 - 0.5) * 0.18;
            vec3 wn_wf = normalize(n + wf_tan * rip_u + vec3(0.0, rip_v, 0.0));

            float ndotv_wf = max(dot(wn_wf, view_dir), 0.0);
            float fresnel_wf = 0.04 + 0.96 * pow(1.0 - ndotv_wf, 4.5);
            vec3 refl_wf = sky_gradient(reflect(-view_dir, wn_wf), light_dir) * mix(0.45, 0.88, day_t);

            vec3 wf_core = mix(vec3(0.012, 0.055, 0.075), vec3(0.065, 0.46, 0.49), day_t);
            vec3 wf_foam_col = mix(vec3(0.16, 0.22, 0.34), vec3(0.98, 0.99, 1.00), day_t);
            float wf_light = 0.46 + 0.54 * shadow * (0.45 + 0.55 * max(dot(wn_wf, light_dir), 0.0));

            // Arkadan güneş alan şelale sis/köpük parıltısı (SSS)
            float wf_sss = pow(max(dot(-view_dir, light_dir), 0.0), 3.0) * shadow * active_int;
            vec3 wf_glow = mix(vec3(0.04, 0.14, 0.18), vec3(0.55, 0.92, 0.96), day_t) * wf_sss * (0.28 + 0.45 * plunge_mist);

            vec3 half_wf = normalize(light_dir + view_dir);
            float wf_spec = pow(max(dot(wn_wf, half_wf), 0.0), 140.0) * active_int * shadow * 1.15;

            vec3 wf_lit = mix(wf_core, refl_wf, fresnel_wf * 0.42) * wf_light;
            wf_lit = mix(wf_lit, wf_foam_col * (0.58 + 0.42 * shadow), wf_foam * 0.88);
            wf_lit += light_col * wf_spec * (1.0 - wf_foam * 0.55) + wf_glow;

            lit = wf_lit;
            out_alpha = clamp(0.74 + wf_foam * 0.24, 0.74, 0.98);
        } else {
            // Yatay su yüzeyi: okyanus / göl + yükseltilmiş akan nehirler (> 64.5 m)
            float river_t = smoothstep(64.5, 65.5, v_world_pos.y);
            float high_lake_t = smoothstep(66.0, 82.0, v_world_pos.y);

            // Çok oktavlı rüzgar + nehir akış dalga normalleri (alan bükümlü -> 0 satranç tahtası / moiré!)
            float wave_amp = clamp(0.75 + wind_spd * 0.14, 0.75, 2.05);
            float dist_norm_damp = 1.0 - smoothstep(45.0, 260.0, dist) * 0.82;
            vec2 w_drift = wind_dir * (time * (0.65 + wind_spd * 0.28));
            vec2 wp_w = wp - w_drift;
            float w_warp = (noise2(wp_w * 0.085 + vec2(3.7, -5.1)) - 0.5) * 3.2;
            float wu = dot(wp_w, wind_dir) + w_warp;
            float wv = dot(wp_w, wind_perp) - w_warp * 0.75;

            float w1 = sin(wu * 1.15 + wv * 0.68 + time * 1.18) * 0.020 * wave_amp;
            float w2 = cos(wv * 1.65 - wu * 0.92 - time * 0.98) * 0.017 * wave_amp;
            float w3 = sin((wu * 0.82 - wv * 1.38) * 2.35 + time * 2.05) * 0.011 * wave_amp;
            float w4 = cos((wu * 1.44 + wv * 0.76) * 3.20 - time * 1.85) * 0.008 * wave_amp;
            float w5 = sin(wu * 6.4 - wv * 4.9 + time * 2.95) * 0.005 * detail_near * wave_amp;
            vec2 wn_uv = wp * 4.2 - w_drift * 0.95;
            float wn_c = noise2(wn_uv);
            vec2 w6_grad = vec2(
                noise2(wn_uv + vec2(0.18, 0.0)) - wn_c,
                noise2(wn_uv + vec2(0.0, 0.18)) - wn_c
            ) * (0.075 * detail_near * wave_amp);

            // Yükseltilmiş akan nehirler için yönlü akıntı dalgacıkları
            float flow_ang = noise2(wp * 0.012) * 6.2831853;
            vec2 flow_dir = normalize(mix(wind_dir, vec2(cos(flow_ang), sin(flow_ang)), 0.75));
            vec2 flow_perp = vec2(-flow_dir.y, flow_dir.x);
            vec2 f_uv = vec2(dot(wp, flow_dir), dot(wp, flow_perp));
            float r_rip1 = sin(f_uv.x * 2.2 - time * 5.2 + sin(f_uv.y * 3.4) * 0.8) * 0.024;
            float r_rip2 = (noise2(vec2(f_uv.x * 1.6 - time * 3.6, f_uv.y * 4.4)) - 0.5) * 0.032;
            vec2 river_grad = (flow_dir * r_rip1 + flow_perp * r_rip2) * river_t;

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

            vec2 w_grad = (wind_dir * (w1 + w3 + w5) + wind_perp * (w2 + w4 - w5) + w6_grad) * dist_norm_damp
                        + river_grad + ripple_grad;
            vec3 wn = normalize(vec3(w_grad.x, 1.0, w_grad.y));
            n = wn;

            // Schlick Fresnel (su F0 = 0.02) + senkron gökyüzü & bulut yansıması
            float ndotv = max(dot(wn, view_dir), 0.0);
            float fresnel = 0.02 + 0.98 * pow(1.0 - ndotv, 5.0);
            vec3 refl_dir = reflect(-view_dir, wn);
            vec3 refl_col = sky_gradient(refl_dir, light_dir) * mix(0.65, 0.96, day_t);

            // Gökyüzündeki bulut katmanı (volumetric_clouds.frag) ile birebir hız/ölçek/kapalılıkta su yansıması
            if (refl_dir.y > 0.02 && scene.cloud_params.x > 0.5) {
                float r_mid_y = max(0.5 * (scene.cloud_params.y + scene.cloud_params.z), v_world_pos.y + 80.0);
                float t_rc = max(r_mid_y - v_world_pos.y, 120.0) / max(refl_dir.y, 0.06);
                const vec2 r_wind = vec2(22.0, 10.0);
                vec2 r_xz = v_world_pos.xz + refl_dir.xz * t_rc + r_wind * time;
                vec2 rw = vec2(
                    noise2(r_xz * 0.00145 + vec2(5.2, -3.7)) - 0.5,
                    noise2(r_xz * 0.00145 + vec2(-8.1, 6.4)) - 0.5
                ) * 145.0;
                vec2 rp_c = r_xz + rw;
                float r_macro = noise2(rp_c * 0.00195) * 0.54
                              + noise2(rp_c * 0.00440 + vec2(17.3, -9.1)) * 0.30
                              + noise2(rp_c * 0.00960 + vec2(-5.4, 23.7)) * 0.16;
                float r_overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);
                float r_cov = clamp(scene.cloud_params.w + r_overcast * 0.16, 0.05, 0.96);
                float r_th = (1.0 - r_cov * 0.82) - r_overcast * 0.12;
                float r_cl = smoothstep(r_th, r_th + 0.20, r_macro) * smoothstep(0.02, 0.14, refl_dir.y);
                vec3 r_cl_col = mix(vec3(0.03, 0.04, 0.09), mix(vec3(0.95, 0.88, 0.78), vec3(1.0, 0.62, 0.36), sunset_t), day_t);
                r_cl_col = mix(r_cl_col, vec3(0.32, 0.36, 0.44) * mix(0.12, 1.0, day_t), r_overcast * 0.60)
                         + vec3(0.55, 0.72, 1.0) * scene.wind_params.w * 0.55;
                refl_col = mix(refl_col, r_cl_col, r_cl * mix(0.48, 0.78, r_overcast));
            }

            // Gece: gümüş-mavi ay yolu + yansıyan aurora tonu (gündüz suyu etkilenmez)
            float water_night = smoothstep(0.02, -0.20, sun_dir.y) * (1.0 - clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0) * 0.9);
            if (water_night > 0.005) {
                vec3 moon_ref = -sun_dir;
                float m_rd = max(dot(refl_dir, moon_ref), 0.0);
                float moon_up = smoothstep(-0.02, 0.10, moon_ref.y);
                float moon_path = (pow(m_rd, 900.0) * 3.0 + pow(m_rd, 120.0) * 0.55 + pow(m_rd, 14.0) * 0.05) * moon_up;
                refl_col += vec3(0.62, 0.78, 1.0) * moon_path * water_night * shadow * 0.6;
                if (refl_dir.y > 0.04) {
                    refl_col += water_aurora_ribbon(refl_dir, time) * water_night * 0.85;
                }
            }

            // Keskin güneş parıltıları (sparkle glint + dar + geniş güneş yolu)
            vec3 half_v = normalize(light_dir + view_dir);
            float ndoth = max(dot(wn, half_v), 0.0);
            float glint_n = noise2(wp * 9.5 - w_drift * 1.45 + vec2(time * 0.9, -time * 0.7));
            float spec_sparkle = pow(ndoth, 768.0) * (0.65 + 1.35 * smoothstep(0.48, 0.86, glint_n)) * active_int * shadow;
            float spec_tight = pow(ndoth, 220.0) * active_int * shadow;
            float spec_broad = pow(ndoth, 32.0) * active_int * shadow * 0.16;

            // Gerçek sahne derinliği (depth_tex) ve ekran-uzayı kırılma (scene_color_tex)
            float ray_depth = 24.0;
            float vert_depth = 18.0;
            vec3 underwater_bg = vec3(0.0);
#if WATER_PASS == 1
            vec2 screen_uv = clamp(gl_FragCoord.xy / max(scene.screen_hud_params.xy, vec2(1.0)), vec2(0.001), vec2(0.999));
            float raw_scene_z = texture(depth_tex, screen_uv).r;
            // D32_SFLOAT normal-Z'de z_near=0.1m iken 500m'de z=0.9998 olur; 0.9999995 ile 1km+ boyunca sıfır kesilme!
            if (raw_scene_z < 0.9999995) {
                vec4 clip_s = vec4(screen_uv * 2.0 - 1.0, raw_scene_z, 1.0);
                vec4 world_s = scene.inv_view_proj * clip_s;
                vec3 scene_rel = world_s.xyz / max(abs(world_s.w), 1e-5) * sign(world_s.w);
                float far_d_t = smoothstep(540.0, 960.0, dist);
                ray_depth = mix(clamp(length(scene_rel) - dist, 0.0, 48.0), 24.0, far_d_t);
                vert_depth = mix(clamp(v_rel_pos.y - scene_rel.y, 0.0, 36.0), 18.0, far_d_t);
            }

            // Kırılmış UV ile su altı sahne rengini oku (kıyı/kaya üstüne taşmayı derinlik testiyle engelle!)
            float refr_strength = 0.032 * smoothstep(0.05, 1.8, ray_depth) / (1.0 + dist * 0.035);
            vec2 refr_uv = clamp(screen_uv + wn.xz * refr_strength, vec2(0.002), vec2(0.998));
            float raw_refr_z = texture(depth_tex, refr_uv).r;
            vec2 valid_uv = (raw_refr_z > gl_FragCoord.z) ? refr_uv : screen_uv;
            underwater_bg = texture(scene_color_tex, valid_uv).rgb;
#endif

            // Kıyıya yakınlık: gerçek derinlik + organik kıyı gürültüsü (tüm LOD'larda tutarlı!)
            float coast_n = noise2(wp * 0.52) * 0.62 + noise2(wp * 1.85) * 0.38;
            float depth_shore = 1.0 - smoothstep(0.04, 1.45, vert_depth + (coast_n - 0.5) * 0.22);
            float ao_raw = clamp((0.96 - v_ao) * 2.9, 0.0, 1.0);
            float shore = max(depth_shore, is_smooth ? 0.0 : ao_raw * 0.65);
            float shallow_band = 1.0 - smoothstep(0.3, 8.5, vert_depth);
            float shoal_macro = noise2(wp * 0.008) * 0.65 + noise2(wp * 0.025) * 0.35;

            // Fiziksel Beer-Lambert soğurma: berrak soğuk buzul sığlığı -> derin Kuzey fiyort mavisi -> koyu arduvaz derinlik
            float eff_ray_depth = max(ray_depth, vert_depth * 0.85);
            vec3 beer_t = exp(-eff_ray_depth * vec3(0.46, 0.16, 0.13));
            float mid_weight = exp(-vert_depth * 0.095);
            float shallow_weight = clamp(max(shallow_band, river_t * 0.55), 0.0, 1.0);

            vec3 shallow_col = mix(vec3(0.010, 0.036, 0.048), vec3(0.055, 0.25, 0.30), day_t);
            vec3 mid_col     = mix(vec3(0.005, 0.022, 0.038), vec3(0.016, 0.125, 0.195), day_t);
            vec3 deep_col    = mix(vec3(0.002, 0.010, 0.024), vec3(0.006, 0.036, 0.088), day_t);
            vec3 water_col = mix(deep_col, mid_col, clamp(mid_weight + shoal_macro * 0.14, 0.0, 1.0));
            water_col = mix(water_col, shallow_col, clamp(shallow_band * 0.90, 0.0, 1.0));
            vec3 water_body = water_col * (0.48 + 0.52 * shadow);

            // Dalga tepelerinden arkadan süzülen serin buzul-yeşim subsurface scattering (SSS)
            float wave_crest_h = clamp((w1 + w2) * 14.0 * dist_norm_damp + 0.5, 0.0, 1.0);
            float sss_back = pow(max(dot(-view_dir, light_dir), 0.0), 3.2);
            float sss_graz = pow(1.0 - ndotv, 2.2);
            float sss_amt = (sss_back * 0.72 + sss_graz * 0.28) * wave_crest_h * shadow * active_int;
            vec3 water_sss = mix(vec3(0.012, 0.09, 0.12), vec3(0.045, 0.28, 0.34), day_t) * sss_amt * (0.38 + 0.28 * shallow_weight);
            water_body += water_sss;

            // Sığ suda ve berrak kumsalda yüzeyden görünen Voronoi kostik parıltısı
            float caust_vis = clamp(max(shallow_band, max(river_t * 0.55, high_lake_t * 0.45)), 0.0, 1.0);
            if (caust_vis > 0.05 && dist < 130.0) {
                vec2 sc_pair = dual_voronoi_caustics(wp * 0.95, time);
                float sc_fade = 1.0 - smoothstep(55.0, 130.0, dist);
                vec3 sc_col = light_col * vec3(sc_pair.x * 0.78, (sc_pair.x + sc_pair.y) * 0.68, sc_pair.y * 1.04);
                water_body += sc_col * caust_vis * shadow * active_int * 0.28 * sc_fade;
            }

            // Kırılmış su altı görüntüsü ile su gövdesinin fiziksel Beer-Lambert birleşimi
            vec3 refr_lit = underwater_bg * beer_t + water_body * (1.0 - beer_t);

            // Organik kıyı temas köpüğü + hareketli dantel dalga izleri (0..1.15 m sığlık)
            float contact_line = (1.0 - smoothstep(0.02, 0.26, vert_depth + (coast_n - 0.5) * 0.10))
                * smoothstep(0.0, 0.04, vert_depth);
            float shore_zone = (1.0 - smoothstep(0.06, 1.15, vert_depth + (coast_n - 0.5) * 0.18))
                * smoothstep(0.0, 0.06, vert_depth);
            float lap_wave = sin(vert_depth * 7.8 - time * 2.1 + coast_n * 5.2);
            float foam_lace = noise2(wp * 2.4 - w_drift * 0.45) * 0.58 + noise2(wp * 6.4 + w_drift * 0.35) * 0.42;
            float foam_dist_fade = 1.0 - smoothstep(130.0, 260.0, dist);
            float shore_foam = (
                contact_line * smoothstep(0.32, 0.68, foam_lace) * 0.78
                + shore_zone * smoothstep(0.18, 0.80, lap_wave * 0.5 + 0.5) * smoothstep(0.40, 0.74, foam_lace) * 0.72
            ) * foam_dist_fade;

            float wind_gust = smoothstep(5.5, 10.5, wind_spd);
            float crest = smoothstep(
                0.72,
                0.92,
                noise2(wp * 0.85 - w_drift * 0.75) * 0.6 + noise2(wp * 2.4 - w_drift * 1.1) * 0.4
            );
            float whitecap = crest * wind_gust * (1.0 - smoothstep(120.0, 320.0, dist)) * 0.42;
            float foam_mask = clamp(shore_foam + ripple_foam * 0.55 + whitecap, 0.0, 1.0);
            vec3 foam_col = mix(vec3(0.18, 0.25, 0.34), vec3(0.92, 0.96, 0.99), day_t) * (0.62 + 0.38 * shadow);

            // Kıyının tam ucunda yumuşak Fresnel sönümü -> taş/kum ile su arasında doğal geçiş
            float edge_fade = smoothstep(0.0, 0.36, vert_depth);
            vec3 surf_lit = mix(refr_lit, refl_col, clamp(fresnel * 0.88 * edge_fade, 0.0, 0.90));
            surf_lit += light_col * (spec_sparkle * 2.8 + spec_tight * 1.45 + spec_broad) * edge_fade;
            surf_lit = mix(surf_lit, foam_col, foam_mask * 0.82);

            float surf_alpha = 1.0;

            float water_surf_y = v_world_pos.y;
            float sub_t_water = cam_in_water
                ? ((cam_pos.y <= 64.5)
                    ? smoothstep(64.25, 63.35, cam_pos.y)
                    : smoothstep(water_surf_y + 0.25, water_surf_y - 0.15, cam_pos.y))
                : 0.0;
            sub_t = sub_t_water;
            if (sub_t_water > 0.001) {
                // Su altından yukarı bakış: berrak Snell Penceresi + canlı güneş kırılması + doğal TIR halkası
                float up_cos = max(dot(-wn, view_dir), 0.0);
                float snell_win = smoothstep(0.36, 0.64, up_cos);
                vec3 tir_col = mix(vec3(0.005, 0.024, 0.036), vec3(0.018, 0.185, 0.205), day_t);
                vec3 sky_up = sky_gradient(-view_dir + wn * 0.16, light_dir) * mix(0.55, 0.88, day_t) * vec3(0.72, 0.96, 0.98);
                float uw_sun_disc = pow(max(dot(-view_dir + wn * 0.12, light_dir), 0.0), 48.0) * active_int * snell_win;
                sky_up += light_col * uw_sun_disc * 1.45;
                vec3 snell_lit = mix(tir_col, sky_up, snell_win);
                float snell_alpha = mix(0.74, 0.18, snell_win);
                lit = mix(surf_lit, snell_lit, sub_t_water);
                out_alpha = mix(surf_alpha, snell_alpha, sub_t_water);
            } else {
                lit = surf_lit;
                out_alpha = surf_alpha;
            }
        }
    } else {
        bool in_sea_under = (v_world_pos.y < 64.0)
            && (cam_in_water || (scene.planet_seed_params.w < 0.5 && !is_underside));
        bool in_lake_under = cam_in_water
            && (cam_pos.y > 64.5)
            && (v_world_pos.y <= cam_pos.y + 10.0)
            && !is_underside;
        if (in_sea_under || in_lake_under) {
            // Su altındaki araziye canlı kromatik Voronoi kostik ağı + berrak Beer-Lambert renk soğurması
            float water_ref_y = (cam_pos.y > 64.5 && cam_in_water) ? (cam_pos.y + 1.5) : 64.0;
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
                lit += caustic_col * shadow * active_int * sun_elev * surf_face * depth_att * caust_dist_fade * 1.18 * lake_fade;
            }
            vec3 absorb = exp(-depth_under * vec3(0.026, 0.0065, 0.0075));
            lit *= mix(vec3(1.0), absorb, 0.48 * lake_fade);
            vec3 uw_tint = mix(vec3(0.004, 0.022, 0.032), vec3(0.020, 0.165, 0.175), day_t);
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
        float cam_h = max(cam_pos.y - 64.0, 0.0);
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
            float ground_haze_sigma = 0.00042 * user_fog_scale * mist_boost * mist_wisp * exp(-max(cam_pos.y - 64.0, 0.0) * 0.0038);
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
        // sky_hud.frag ile uyumlu Rayleigh + Mie atmosfer gökyüzü ve güneş in-scattering
        vec3 rd_sky = -view_dir;
        float atmo_vis = 1.0;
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
            vec3 ground_fog = mix(vec3(0.0018, 0.0035, 0.009), vec3(0.24, 0.28, 0.36), day_t);
            sky_exact = mix(sky_exact, ground_fog, smoothstep(0.0, -0.35, rd_sky.y));
        }
        float precip_overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);
        if (precip_overcast > 0.01) {
            vec3 storm_sky = mix(vec3(0.022, 0.028, 0.042), vec3(0.26, 0.29, 0.34), day_t);
            sky_exact = mix(sky_exact, storm_sky, precip_overcast * 0.68);
        }
        if (scene.wind_params.w > 0.001) {
            sky_exact += vec3(0.55, 0.72, 1.0) * scene.wind_params.w * 0.75;
        }
        float sky_sun_vis = smoothstep(-0.08, 0.04, sun_dir.y) * smoothstep(-0.02, 0.02, rd_sky.y);
        if (sky_sun_vis > 0.001) {
            float halo_att = mix(1.0, 0.20, precip_overcast);
            vec3 sun_halo = mix(vec3(1.0, 0.76, 0.46), vec3(1.0, 0.46, 0.20), sunset_t);
            sky_exact += sun_halo * (pow(sdot_sky, 5.5) * 0.42 + clamp(hg_mie * 0.14, 0.0, 1.1)) * 0.50 * sky_sun_vis * halo_att;
        }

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
            float ndl = is_water ? 0.45 : max(dot(pl_n, ldir), 0.14);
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
    if (is_water && !cam_in_water && cam_pos.y > 64.02 && v_world_pos.y < 64.6) {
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
                float t_sea = (64.0 - cam_pos.y) / rd_sea.y;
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

                vec3 refl_sky = compute_ocean_sky_exact(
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

                vec3 hor_sky = compute_ocean_sky_exact(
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

    // Kırılacak gerçek arazi / ağaç voksellerinin yüzeyi üzerinde İŞARET-İÇİ ŞEFFAF, yalnızca ince kenar çizgisi!
    if (!is_water && scene.brush_sphere.w > 2.75 && scene.brush_sphere.w < 3.25) {
        float r = max(scene.point_light_meta.y, 0.16);
        vec3 cell_idx = floor(v_tex_pos - raw_n * 0.25);
        vec3 cell_center_rel = v_rel_pos + ((cell_idx + 0.5) - v_tex_pos) * v_voxel_m;
        vec3 dv = cell_center_rel - scene.brush_sphere.xyz;
        if (dot(dv, dv) <= r * r) {
            vec3 fv_hl = fract(v_tex_pos);
            vec3 ed_hl = min(fv_hl, 1.0 - fv_hl);
            float min_e = (abs(raw_n.y) > 0.5)
                ? min(ed_hl.x, ed_hl.z)
                : ((abs(raw_n.x) > 0.5) ? min(ed_hl.y, ed_hl.z) : min(ed_hl.x, ed_hl.y));
            float vox_wire = 1.0 - smoothstep(0.02, 0.075, min_e);
            if (vox_wire > 0.01) {
                col = mix(col, vec3(0.95, 0.97, 0.94), vox_wire * 0.72);
            }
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

    // Doğrudan lineer HDR çıkışı (`post_process.frag` Bloom + Auto-Exposure + ACES + Gamma + FXAA uygular!)
    out_color = vec4(max(col, vec3(0.0)), out_alpha);
}
