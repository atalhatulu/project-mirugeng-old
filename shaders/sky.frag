#version 460

layout(location = 0) in vec2 v_uv;

layout(std140, set = 0, binding = 0) uniform SceneUBO {
    mat4 view_proj;
    mat4 inv_view_proj;
    mat4 light_vp[2];
    vec4 cam_pos_time;
    vec4 sun_dir_intensity;
    vec4 fog_color_density;
    vec4 screen_hud_params; // x: width, y: height, z: hud_enabled, w: wireframe
    vec4 shadow_params;
    vec4 planet_seed_params; // x: seed offset X (m), y: seed offset Z (m)
    vec4 brush_sphere;       // xyz: kamera-göreli küre merkezi (m), w: yarıçap (m)
    vec4 weather_params;     // x: rain, y: snow, z: wetness, w: snow_cover
    vec4 wind_params;        // x: wind_x, y: wind_z, z: precip_time, w: lightning_flash
    vec4 point_light_meta;   // x: light_count, yzw: 3D preview box half_extents (hx, hy, hz)
} scene;

layout(std430, set = 0, binding = 1) readonly buffer HudOverlay {
    uint hud_data[];
};

layout(std430, set = 0, binding = 4) readonly buffer PlanetAtlasBuf {
    vec4 atlas_data[]; // 512 x 256: x=elevation_m, y=uplift, z=temperature, w=moisture
};

layout(push_constant) uniform OverlayPush {
    vec4 mode_pad; // x: 0.0 = sky pass, 1.0 = hud+crosshair pass
    uvec4 cascade_pad;
} pc;

layout(location = 0) out vec4 out_color;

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

vec3 hash33(vec3 p) {
    p = fract(p * vec3(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yxz + 33.33);
    return fract((p.xxy + p.yxx) * p.zyx);
}

float vnoise2(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash21(i), hash21(i + vec2(1.0, 0.0)), f.x),
        mix(hash21(i + vec2(0.0, 1.0)), hash21(i + vec2(1.0, 1.0)), f.x),
        f.y
    );
}

float fbm_cloud(vec2 p) {
    float s = 0.0;
    float a = 0.5;
    for (int i = 0; i < 4; ++i) {
        s += vnoise2(p) * a;
        p *= 2.04;
        a *= 0.5;
    }
    return s;
}

// 3B küresel yıldız alanı (çok katmanlı, karacisim renk sıcaklığı ve hafif titreşimli parıltı)
vec3 star_layer(vec3 rd, float scale, float time, float boost) {
    vec3 p = rd * scale;
    vec3 cell = floor(p);
    vec3 f = fract(p) - 0.5;
    vec3 rnd = hash33(cell);
    vec3 star_pos = (rnd - 0.5) * 0.74;
    float d = length(f - star_pos);
    float bright = smoothstep(0.89, 0.996, rnd.z);
    if (bright <= 0.0) {
        return vec3(0.0);
    }
    float radius = mix(0.020, 0.068, bright);
    float core = pow(smoothstep(radius, radius * 0.08, d), 1.4) + 0.12 * exp(-d * d / (radius * radius * 4.0));
    float twinkle = 0.88 + 0.12 * sin(time * (1.6 + rnd.x * 3.8) + rnd.y * 62.8) * sin(time * 0.7 + rnd.z * 40.0);
    // O/B mavi-beyaz, A saf beyaz, G/K sıcak kehribar yıldız spektrumu
    vec3 warm_star = vec3(1.00, 0.72, 0.44);
    vec3 white_star = vec3(0.96, 0.97, 1.00);
    vec3 cool_star = vec3(0.66, 0.82, 1.00);
    vec3 star_col = (rnd.x < 0.45)
        ? mix(warm_star, white_star, rnd.x / 0.45)
        : mix(white_star, cool_star, (rnd.x - 0.45) / 0.55);
    return star_col * core * pow(bright, 1.25) * twinkle * boost;
}

#include "common_atmo.glsl"

// Ay diski üzerinde prosedürel krater kabartması (Voronoi çember + aydınlık kenar halkası)
float moon_crater_layer(vec2 p, float scale) {
    vec2 g = p * scale;
    vec2 cell = floor(g);
    vec2 f = fract(g);
    float min_d = 1.5;
    float min_id = 0.0;
    for (int y = -1; y <= 1; ++y) {
        for (int x = -1; x <= 1; ++x) {
            vec2 off = vec2(float(x), float(y));
            vec2 rnd = vec2(hash21(cell + off), hash21(cell + off + vec2(37.2, 91.7)));
            vec2 pos = off + 0.20 + rnd * 0.60 - f;
            float d = length(pos);
            if (d < min_d) {
                min_d = d;
                min_id = rnd.x;
            }
        }
    }
    float r = mix(0.18, 0.42, min_id);
    float bowl = smoothstep(r, r * 0.15, min_d) * -0.26;
    float rim = exp(-pow((min_d - r) / (r * 0.24), 2.0)) * 0.34;
    return (bowl + rim) * smoothstep(0.25, 0.92, min_id);
}

// Rust (`greedy_mesher.rs`) ile %100 BİREBİR AYNI kıta, okyanus ve dağ fonksiyonu (tek bütün dünya!)
float shared_hash2(vec2 ip) {
    vec3 p3 = fract(vec3(ip.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

float shared_noise2(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    float a = shared_hash2(i);
    float b = shared_hash2(i + vec2(1.0, 0.0));
    float c = shared_hash2(i + vec2(0.0, 1.0));
    float d = shared_hash2(i + vec2(1.0, 1.0));
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

float shared_fbm2(vec2 p, int octaves) {
    float sum = 0.0;
    float amp = 0.5;
    float norm = 0.0;
    for (int i = 0; i < octaves; ++i) {
        sum += shared_noise2(p) * amp;
        norm += amp;
        p = p * 2.03 + vec2(13.7, -9.4);
        amp *= 0.5;
    }
    return sum / norm;
}

float shared_soft_ridged2(vec2 p, int octaves) {
    float sum = 0.0;
    float amp = 0.5;
    float norm = 0.0;
    for (int i = 0; i < octaves; ++i) {
        float v = shared_noise2(p) * 2.0 - 1.0;
        float n = clamp(1.0 - sqrt(v * v + 0.05), 0.0, 1.0);
        sum += n * amp;
        norm += amp;
        p = p * 2.04 + vec2(-7.3, 11.9);
        amp *= 0.48;
    }
    return sum / norm;
}


void main() {
        vec2 ndc = v_uv * 2.0 - 1.0;
        // Kamera-merkezli (RTE) inv_view_proj: 2.600 km yörüngede bile 0 kayan nokta titremesi!
        vec4 p_mid = scene.inv_view_proj * vec4(ndc, 0.5, 1.0);
        vec3 rd = normalize(p_mid.xyz / p_mid.w);
        vec3 sun_dir = normalize(scene.sun_dir_intensity.xyz);
        vec3 moon_dir = -sun_dir;
        float time = scene.cam_pos_time.w;

        float cam_y = scene.cam_pos_time.y;
        float day_t = smoothstep(-0.10, 0.24, sun_dir.y);
        float sunset_t = smoothstep(-0.18, 0.08, sun_dir.y) * (1.0 - smoothstep(0.14, 0.45, sun_dir.y));
        float twilight_t = smoothstep(-0.22, -0.02, sun_dir.y) * (1.0 - smoothstep(0.02, 0.24, sun_dir.y));
        float night_t = smoothstep(0.12, -0.14, sun_dir.y);
        float atmo_vis = 1.0;

        vec3 fog_lin = clamp(scene.fog_color_density.xyz, 0.0, 1.0);
        float precip_overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);
        vec3 col = compute_rayleigh_mie_sky(
            rd,
            sun_dir,
            fog_lin,
            day_t,
            sunset_t,
            twilight_t,
            atmo_vis,
            precip_overcast,
            scene.wind_params.w
        );

        // Çok katmanlı yıldız alanı + eğik Samanyolu kuşağı (gece gökyüzü)
        float star_vis = night_t * smoothstep(-0.02, 0.22, rd.y) * (1.0 - precip_overcast * 0.85);
        if (star_vis > 0.01) {
            vec3 gal_z = normalize(vec3(0.42, 0.36, 0.83));
            vec3 gal_x = normalize(cross(vec3(0.0, 1.0, 0.0), gal_z));
            vec3 gal_y = cross(gal_z, gal_x);
            float gal_lat = dot(rd, gal_z);
            float gal_lon = atan(dot(rd, gal_y), dot(rd, gal_x));

            float mw_band = exp(-gal_lat * gal_lat * 22.0);
            float mw_core = exp(-pow(gal_lon - 0.55, 2.0) * 0.9) * exp(-gal_lat * gal_lat * 10.0);
            vec2 gal_uv = vec2(gal_lon * 1.6, gal_lat * 4.2);
            float mw_cloud = fbm_cloud(gal_uv + vec2(3.1, -1.7));
            float mw_dust = smoothstep(0.36, 0.70, fbm_cloud(gal_uv * 2.3 + vec2(-2.4, 4.8)));
            float dust_rift = 1.0 - exp(-gal_lat * gal_lat * 180.0) * mw_dust * 0.78;
            vec3 mw_col = mix(vec3(0.032, 0.050, 0.115), vec3(0.11, 0.088, 0.072), mw_core * 0.72);
            vec3 milky_way = mw_col * (mw_band + mw_core * 0.55) * smoothstep(0.24, 0.78, mw_cloud) * dust_rift * 0.72;

            float mw_star_boost = 1.0 + mw_band * 1.35;
            vec3 stars = star_layer(rd, 115.0, time, 2.4) * mw_star_boost
                + star_layer(rd, 210.0, time, 1.35) * mw_star_boost
                + star_layer(rd, 340.0, time, 0.72) * (1.0 + mw_band * 1.8);
            col += (stars + milky_way) * star_vis;
        }

        // Aurora Borealis: yalnızca gece (gündüz/gün batımında sıfır), yağışta sönük
        float aurora_vis = smoothstep(0.02, -0.20, sun_dir.y) * (1.0 - precip_overcast * 0.9);
        if (aurora_vis > 0.005) {
            col += aurora_ribbon(rd, time) * aurora_vis;
        }

        // Net, okunaklı Güneş diski + sıkı altın korona (30° beyaz patlama yapmadan belirgin güneş!)
        float sun_vis = smoothstep(-0.08, 0.04, sun_dir.y) * smoothstep(-0.02, 0.02, rd.y);
        if (sun_vis > 0.001) {
            float sdot = max(dot(rd, sun_dir), 0.0);
            float halo_att = mix(1.0, 0.18, precip_overcast);
            float disk_att = mix(1.0, 0.06, smoothstep(0.12, 0.88, precip_overcast));
            vec3 sun_halo = mix(vec3(1.0, 0.78, 0.44), vec3(1.0, 0.42, 0.14), sunset_t);
            col += sun_halo * pow(sdot, 12.0) * 0.16 * sun_vis * halo_att;
            col += vec3(1.0, 0.86, 0.58) * pow(sdot, 96.0) * 0.36 * sun_vis * disk_att;
            float sun_disk = smoothstep(0.9986, 0.99915, sdot);
            float sun_core = smoothstep(0.9992, 0.99965, sdot);
            vec3 limb_col = mix(vec3(4.8, 3.6, 1.9), vec3(5.6, 2.1, 0.65), sunset_t);
            vec3 core_col = mix(vec3(7.5, 6.8, 5.2), vec3(7.2, 3.8, 1.4), sunset_t);
            col += mix(limb_col, core_col, sun_core) * sun_disk * sun_vis * disk_att;
        }

        // Kraterli, kabartmalı & hâleli Ay diski (lineer HDR: disk ~2.2 -> yumuşak ay halesi)
        float moon_vis = smoothstep(-0.06, 0.06, moon_dir.y) * smoothstep(-0.02, 0.02, rd.y);
        if (moon_vis > 0.001) {
            float mdot = max(dot(rd, moon_dir), 0.0);
            float moon_att = mix(1.0, 0.12, smoothstep(0.15, 0.88, precip_overcast));
            col += vec3(0.16, 0.28, 0.52) * pow(mdot, 10.0) * 0.24 * moon_vis * moon_att;
            col += vec3(0.55, 0.68, 0.90) * pow(mdot, 96.0) * 0.42 * moon_vis * moon_att;
            if (mdot > 0.99920) {
                vec3 m_ref = (abs(moon_dir.y) < 0.95) ? vec3(0.0, 1.0, 0.0) : vec3(1.0, 0.0, 0.0);
                vec3 m_right = normalize(cross(m_ref, moon_dir));
                vec3 m_up = cross(moon_dir, m_right);
                vec2 mp = vec2(dot(rd, m_right), dot(rd, m_up)) / 0.0365;
                float r2 = dot(mp, mp);
                float edge_aa = smoothstep(1.02, 0.92, sqrt(r2));
                if (edge_aa > 0.001) {
                    float nz = sqrt(max(1.0 - r2, 0.0));
                    vec3 m_norm = normalize(vec3(mp.x * 0.85, mp.y * 0.85, nz));
                    float maria = fbm_cloud(mp * 2.1 + vec2(4.2, -2.9));
                    float highland = fbm_cloud(mp * 6.5 - vec2(1.8, 5.1));
                    float craters = moon_crater_layer(mp, 5.5) + moon_crater_layer(mp + vec2(3.7, -1.9), 11.5) * 0.55;
                    float relief_shade = clamp(dot(m_norm, normalize(vec3(0.32, 0.24, 0.92))) * 0.45 + 0.65 + craters, 0.25, 1.25);
                    float limb = 0.72 + 0.28 * nz;
                    vec3 moon_albedo = mix(vec3(0.34, 0.37, 0.44), vec3(0.78, 0.82, 0.88), smoothstep(0.34, 0.70, maria));
                    moon_albedo *= mix(0.88, 1.10, highland) * relief_shade * limb;
                    vec3 moon_hdr = moon_albedo * 2.35;
                    col = mix(col, moon_hdr, edge_aa * moon_vis * moon_att);
                }
            }
        }

        // Yüksek İrtifa Sirüs Bulutları (bulut modu kapalıyken çizilmez)
        if (pc.mode_pad.y > 0.5 && cam_y < 28000.0) {
            float hi_vis = 1.0 - smoothstep(14000.0, 28000.0, cam_y);
            float sun_fwd = clamp(dot(rd, sun_dir) * 0.5 + 0.5, 0.0, 1.0);
            vec3 cirrus_mid = mix(vec3(0.90, 0.86, 0.84), vec3(1.0, 0.97, 0.92), sun_fwd);
            vec3 cirrus_gold = mix(vec3(0.76, 0.44, 0.48), vec3(1.0, 0.64, 0.34), pow(sun_fwd, 1.4));
            vec3 cirrus_day = mix(cirrus_mid, cirrus_gold, sunset_t);
            vec3 cirrus_night = vec3(0.06, 0.09, 0.17);
            vec3 cloud_col = mix(cirrus_night, cirrus_day, day_t);

            // Katman 1: 9,200 m geniş sirrostratus / örs örtüsü
            float dy1 = 9200.0 - cam_y;
            if ((dy1 * rd.y) > 0.0 && abs(rd.y) > 0.03) {
                float t_c1 = dy1 / rd.y;
                if (t_c1 > 80.0 && t_c1 < 95000.0) {
                    vec2 c_uv1 = (scene.cam_pos_time.xz + rd.xz * t_c1) * 0.000075 + vec2(time * 0.011, time * 0.0045);
                    float cl1 = fbm_cloud(c_uv1);
                    float dist_fade1 = exp(-t_c1 * 0.000022);
                    float mask1 = smoothstep(0.48, 0.78, cl1) * smoothstep(0.03, 0.18, abs(rd.y)) * dist_fade1;
                    col = mix(col, cloud_col, mask1 * mix(0.18, 0.38, day_t) * hi_vis);
                }
            }
            // Katman 2: 10,600 m yüksek jet-stream sirüs şeritleri
            float dy2 = 10600.0 - cam_y;
            if ((dy2 * rd.y) > 0.0 && abs(rd.y) > 0.03) {
                float t_c2 = dy2 / rd.y;
                if (t_c2 > 80.0 && t_c2 < 110000.0) {
                    vec2 c_uv2 = (scene.cam_pos_time.xz + rd.xz * t_c2) * vec2(0.000055, 0.00014) + vec2(time * 0.018, -time * 0.006);
                    float cl2 = fbm_cloud(c_uv2);
                    float dist_fade2 = exp(-t_c2 * 0.000018);
                    float mask2 = smoothstep(0.52, 0.80, cl2) * smoothstep(0.03, 0.20, abs(rd.y)) * dist_fade2;
                    col = mix(col, cloud_col * 1.04, mask2 * mix(0.14, 0.30, day_t) * hi_vis);
                }
            }
        }

        // Su altı gökyüzü: yukarıda Snell Penceresi (kırılmış gökyüzü konisi), çevrede koyu-teal tam iç yansıma (TIR)
        bool cam_in_water = (scene.planet_seed_params.w < -0.5);
        if (cam_in_water) {
            float uw_sub = (cam_y <= 64.5) ? smoothstep(64.20, 63.35, cam_y) : 1.0;
            if (uw_sub > 0.001) {
                float water_depth = (cam_y <= 64.5) ? max(64.0 - cam_y, 0.35) : 3.0;
                float depth_frac = clamp(water_depth / 38.0, 0.0, 1.0);

                // Su yüzeyi dalga normali (Snell penceresi kenarında organik dalga kırılımı)
                float proj_t = min(water_depth / max(abs(rd.y), 0.12), 48.0);
                vec2 surf_p = scene.cam_pos_time.xz + rd.xz * proj_t;
                float w_scale = smoothstep(0.05, 0.45, max(rd.y, 0.0));
                float rip1 = sin(surf_p.x * 0.85 + time * 1.9 + cos(surf_p.y * 0.72 - time * 1.4));
                float rip2 = cos(surf_p.y * 1.15 - time * 1.6 + sin(surf_p.x * 0.95 + time * 1.7));
                float rip_n = (vnoise2(surf_p * 0.42 + vec2(time * 0.55, -time * 0.38)) - 0.5) * 2.0;
                vec2 wave_grad = vec2(rip1 * 0.055 + rip_n * 0.045, rip2 * 0.055 - rip_n * 0.040) * w_scale;
                vec3 n_surf = normalize(vec3(wave_grad.x, 1.0, wave_grad.y));

                // Derin okyanus tam iç yansıma (TIR) ve uçurum renk gradyanı
                vec3 tir_day_hi = vec3(0.016, 0.135, 0.190);
                vec3 tir_day_mid = vec3(0.007, 0.068, 0.115);
                vec3 tir_day_lo = vec3(0.002, 0.020, 0.044);
                vec3 tir_night = vec3(0.0015, 0.006, 0.014);
                vec3 tir_base = mix(tir_day_lo, tir_day_mid, smoothstep(-0.55, 0.15, rd.y));
                tir_base = mix(tir_base, tir_day_hi, smoothstep(0.15, 0.65, rd.y));
                // Üst yüzeyde hafif dalga parıltısı (tam iç yansıma tavan dokusu)
                float tir_shimmer = (0.86 + 0.28 * clamp((rip1 * rip2) * 0.5 + 0.5, 0.0, 1.0)) * smoothstep(0.0, 0.35, rd.y);
                tir_base *= mix(1.0, tir_shimmer, 0.55);
                tir_base = mix(tir_night, tir_base, day_t) * exp(-water_depth * vec3(0.028, 0.012, 0.008));

                // Su altı ileri güneş saçılımı
                float uw_sdot = max(dot(rd, sun_dir), 0.0);
                vec3 uw_scatter = mix(vec3(0.04, 0.22, 0.28), vec3(0.12, 0.42, 0.48), exp(-water_depth * 0.06))
                    * pow(uw_sdot, 5.0) * day_t * (1.0 - precip_overcast * 0.7) * 0.55;
                vec3 uw_col = tir_base + uw_scatter;

                // Snell Penceresi: kritik açı (~48.6°, cos_c ≈ 0.661) içinden kırılan parlak gökyüzü konisi
                if (rd.y > 0.0) {
                    const float COS_CRIT = 0.6614;
                    float cos_i = dot(rd, n_surf);
                    vec3 refr_rd = refract(rd, -n_surf, 1.333);
                    if (dot(refr_rd, refr_rd) > 0.001) {
                        vec3 sky_rd = normalize(refr_rd);
                        vec3 refr_sky = compute_rayleigh_mie_sky(
                            sky_rd,
                            sun_dir,
                            fog_lin,
                            day_t,
                            sunset_t,
                            twilight_t,
                            1.0,
                            precip_overcast,
                            scene.wind_params.w
                        );
                        // Kırılmış güneş parıltısı (su yüzeyinden süzülen parlak güneş halkası)
                        if (sun_dir.y > -0.06) {
                            float rsdot = max(dot(sky_rd, sun_dir), 0.0);
                            float halo_att = mix(1.0, 0.20, precip_overcast);
                            vec3 s_col = mix(vec3(1.0, 0.88, 0.68), vec3(1.0, 0.48, 0.20), sunset_t);
                            refr_sky += s_col * pow(rsdot, 8.0) * 0.65 * halo_att;
                            refr_sky += vec3(1.0, 0.96, 0.85) * pow(rsdot, 72.0) * 1.85 * halo_att;
                        }
                        // Beer-Lambert su sütunu soğurması + yüzey geçirgenliği
                        vec3 col_absorb = exp(-water_depth * vec3(0.036, 0.011, 0.006));
                        refr_sky = refr_sky * col_absorb * mix(1.22, 0.88, depth_frac);
                        // Kırılan gökyüzüne hafif turkuaz yüzey parlaklığı
                        refr_sky += vec3(0.025, 0.11, 0.14) * day_t * exp(-water_depth * 0.05);

                        float win_t = clamp((cos_i - COS_CRIT) / (1.0 - COS_CRIT), 0.0, 1.0);
                        float fresnel_tir = 0.02 + 0.98 * pow(1.0 - win_t, 3.0);
                        uw_col = mix(refr_sky, uw_col, clamp(fresnel_tir, 0.0, 1.0));
                    }

                    // Snell Penceresi kenarında ışıldayan dalga kırılım halkası
                    float rim_band = exp(-pow((cos_i - COS_CRIT) / 0.055, 2.0));
                    float rim_sparkle = 0.55 + 0.45 * clamp(rip1 * 0.5 + rip2 * 0.5 + 0.5, 0.0, 1.0);
                    vec3 rim_col = mix(vec3(0.04, 0.16, 0.22), vec3(0.28, 0.78, 0.86), day_t);
                    uw_col += rim_col * rim_band * rim_sparkle * exp(-water_depth * 0.045) * 0.42;
                }

                col = mix(col, uw_col, uw_sub);
            }
        }

        // Analitik Sonsuz Okyanus Düzlemi (y = 64.0 m): L3 chunk karesinin bittiği yerde deniz asla kare kutu gibi kesilmez!
        if (cam_y > 64.02 && rd.y < -0.0004 && scene.planet_seed_params.w > -0.5) {
            float t_sea = (64.0 - cam_y) / rd.y;
            vec2 hit_xz = scene.cam_pos_time.xz + rd.xz * t_sea;
            float sea_dist_fade = 1.0 / (1.0 + t_sea * 0.0014);
            vec2 w_dir = vec2(0.84, 0.54);
            vec2 w_drift = w_dir * (time * 0.85);
            vec2 wp = hit_xz * 0.14 - w_drift;
            float n1 = vnoise2(wp * 0.42 + vec2(time * 0.12, -time * 0.08));
            float n2 = vnoise2(wp * 1.15 - vec2(time * 0.18, time * 0.14));
            float nx = (n1 - 0.5) * 0.055 + (n2 - 0.5) * 0.030;
            float nz = (n2 - 0.5) * 0.055 - (n1 - 0.5) * 0.030;
            vec3 wn_sea = normalize(vec3(nx * sea_dist_fade, 1.0, nz * sea_dist_fade));

            vec3 view_dir = -rd;
            float ndotv = max(dot(wn_sea, view_dir), 0.001);
            float fresnel = 0.02 + 0.98 * pow(1.0 - ndotv, 5.0);
            vec3 refl_rd = reflect(rd, wn_sea);
            refl_rd.y = max(refl_rd.y, 0.01);
            vec3 refl_sky = compute_rayleigh_mie_sky(
                normalize(refl_rd),
                sun_dir,
                fog_lin,
                day_t,
                sunset_t,
                twilight_t,
                atmo_vis,
                precip_overcast,
                scene.wind_params.w
            ) * mix(0.65, 0.96, day_t);

            // voxel_mesh.frag deep_col/mid_col ile birebir uyumlu derin okyanus rengi -> 0 dikiş!
            vec3 mid_sea = mix(vec3(0.005, 0.036, 0.046), vec3(0.014, 0.42, 0.44), day_t);
            vec3 deep_sea = mix(vec3(0.002, 0.014, 0.032), vec3(0.005, 0.095, 0.195), day_t);
            float shoal_mac = vnoise2(hit_xz * 0.008) * 0.65 + vnoise2(hit_xz * 0.025) * 0.35;
            vec3 sea_body = mix(deep_sea, mid_sea, clamp(0.21 + shoal_mac * 0.14, 0.0, 1.0));

            vec3 sea_col = mix(sea_body, refl_sky, clamp(fresnel * 0.84, 0.0, 0.88));
            if (sun_dir.y > -0.04) {
                vec3 half_v = normalize(sun_dir + view_dir);
                float ndoth = max(dot(wn_sea, half_v), 0.0);
                vec3 sun_c = mix(vec3(1.0, 0.92, 0.78), vec3(1.0, 0.56, 0.28), sunset_t);
                float spec = pow(ndoth, 180.0) * 1.15 + pow(ndoth, 28.0) * 0.16;
                sea_col += sun_c * spec * day_t * (1.0 - precip_overcast * 0.85);
            }

            // Ufka doğru atmosferik sisle parlak ufuk gökyüzüne pürüzsüz erime (ground_fog kararması yok!)
            vec3 hor_rd = normalize(vec3(rd.x, 0.004, rd.z));
            vec3 hor_sky = compute_rayleigh_mie_sky(
                hor_rd,
                sun_dir,
                fog_lin,
                day_t,
                sunset_t,
                twilight_t,
                atmo_vis,
                precip_overcast,
                scene.wind_params.w
            );
            float base_sigma = max(scene.fog_color_density.w, 0.00018);
            float fog_t = 1.0 - exp(-max(t_sea - 95.0, 0.0) * base_sigma * 0.82);
            float hor_blend = smoothstep(-0.042, -0.001, rd.y);
            vec3 sea_final = mix(sea_col, hor_sky, clamp(max(fog_t, hor_blend * 0.92), 0.0, 1.0));
            col = sea_final;
        }

        float cave_sky_t = smoothstep(4.0, 20.0, scene.planet_seed_params.w);
        if (cave_sky_t > 0.001) {
            col = mix(col, vec3(0.014, 0.017, 0.024), cave_sky_t);
        }

        // Lineer HDR çıkış: tonemap ve gamma 2.2 yalnızca post_process.frag içinde uygulanır!
        out_color = vec4(max(col, vec3(0.0)), 1.0);
        return;
}
