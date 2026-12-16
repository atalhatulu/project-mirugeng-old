// Ortak voksel/su UBO, girdi/çıktı, gürültü, GGX, CSM ve bulut gölgesi yardımcıları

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
layout(location = 10) in vec3 v_com_rel;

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
    vec4 gi_origin_cell;           // xyz: 3B GI hacmi başlangıcı (m), w: hücre boyutu (m)
} scene;

layout(set = 0, binding = 2) uniform sampler2DArrayShadow shadow_map;
#if WATER_PASS == 1
layout(set = 0, binding = 3) uniform sampler2D depth_tex;
layout(set = 0, binding = 7) uniform sampler2D scene_color_tex;
layout(set = 0, binding = 8) uniform sampler2D planar_refl_tex;
#endif
layout(set = 0, binding = 6) uniform sampler2DArray block_textures;
layout(set = 0, binding = 9) uniform sampler3D gi_volume_tex;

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
#include "common_atmo.glsl"

float sample_cascade_pcf(int ci, vec3 world_pos, vec3 normal, vec3 light_dir, float ndotl, bool fast_water) {
    float sun_slope = clamp(1.0 - max(dot(normal, light_dir), 0.0), 0.0, 1.0);
    float cascade_span = (ci == 0) ? max(scene.shadow_params.x * 2.0, 64.0) : max(scene.shadow_params.y * 2.0, 256.0);
    float texel_world = cascade_span * scene.shadow_params.w;
    float vox_bias = min(v_voxel_m * 0.34, (ci == 0) ? 0.18 : 0.54);
    float ug_tight = mix(1.0, 0.52, smoothstep(2.0, 10.0, scene.planet_seed_params.w));
    float n_bias = max(texel_world * 1.05, vox_bias) * (0.68 + 1.10 * sun_slope) * ug_tight;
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
        if (dist < c0_end * 0.80) {
            s = sample_cascade_pcf(0, world_pos, normal, light_dir, ndotl, true);
        } else if (dist < c0_end) {
            float s0 = sample_cascade_pcf(0, world_pos, normal, light_dir, ndotl, true);
            float s1 = sample_cascade_pcf(1, world_pos, normal, light_dir, ndotl, true);
            s = mix(s0, s1, smoothstep(c0_end * 0.80, c0_end, dist));
        } else {
            s = sample_cascade_pcf(1, world_pos, normal, light_dir, ndotl, true);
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

