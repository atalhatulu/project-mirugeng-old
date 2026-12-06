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

// 3B küresel yıldız alanı (zoom yapınca bile keskin, hafif parıldayan yıldızlar!)
vec3 star_layer(vec3 rd, float scale, float time) {
    vec3 p = rd * scale;
    vec3 cell = floor(p);
    vec3 f = fract(p) - 0.5;
    vec3 rnd = hash33(cell);
    vec3 star_pos = (rnd - 0.5) * 0.72;
    float d = length(f - star_pos);
    float bright = smoothstep(0.92, 0.995, rnd.z);
    if (bright <= 0.0) {
        return vec3(0.0);
    }
    float radius = mix(0.024, 0.068, bright);
    float core = pow(smoothstep(radius, radius * 0.10, d), 1.35);
    float twinkle = 0.76 + 0.24 * sin(time * (1.8 + rnd.x * 3.5) + rnd.y * 62.8);
    // Sıcak sarı-turuncu, saf beyaz ve mavi-beyaz yıldız spektrum çeşitliliği
    vec3 star_col = mix(vec3(1.0, 0.80, 0.58), vec3(0.72, 0.86, 1.0), rnd.x);
    return star_col * core * bright * twinkle * 2.8;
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

// Gerçek 3B küre-sürekli gürültü (küre kenarlarında ve kutuplarda 0 uzama / 0 dikiş!)
float shared_hash3(ivec3 p) {
    int h = p.x * 374761393 + p.y * 668265263 + p.z * 2147483647;
    h = (h ^ (h >> 13)) * 1274126177;
    return float((h ^ (h >> 16)) & 0x00FFFFFF) / 16777215.0;
}

float shared_noise3(vec3 p) {
    ivec3 i = ivec3(floor(p));
    vec3 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    float c000 = shared_hash3(i + ivec3(0, 0, 0));
    float c100 = shared_hash3(i + ivec3(1, 0, 0));
    float c010 = shared_hash3(i + ivec3(0, 1, 0));
    float c110 = shared_hash3(i + ivec3(1, 1, 0));
    float c001 = shared_hash3(i + ivec3(0, 0, 1));
    float c101 = shared_hash3(i + ivec3(1, 0, 1));
    float c011 = shared_hash3(i + ivec3(0, 1, 1));
    float c111 = shared_hash3(i + ivec3(1, 1, 1));
    float x00 = mix(c000, c100, f.x);
    float x10 = mix(c010, c110, f.x);
    float x01 = mix(c001, c101, f.x);
    float x11 = mix(c011, c111, f.x);
    return mix(mix(x00, x10, f.y), mix(x01, x11, f.y), f.z);
}

float shared_fbm3(vec3 p, int octaves) {
    float sum = 0.0;
    float amp = 0.5;
    float norm = 0.0;
    for (int i = 0; i < octaves; ++i) {
        sum += shared_noise3(p) * amp;
        norm += amp;
        p = p * 2.03 + vec3(13.7, -9.4, 5.3);
        amp *= 0.5;
    }
    return sum / norm;
}

float shared_ridged3(vec3 p, int octaves) {
    float sum = 0.0;
    float amp = 0.5;
    float norm = 0.0;
    for (int i = 0; i < octaves; ++i) {
        float v = shared_noise3(p) * 2.0 - 1.0;
        float n = clamp(1.0 - sqrt(v * v + 0.05), 0.0, 1.0);
        sum += n * amp;
        norm += amp;
        p = p * 2.04 + vec3(-7.3, 11.9, -4.1);
        amp *= 0.48;
    }
    return sum / norm;
}

// Gerçekçi çok-ölçekli 3B gezegen bulut sistemi (siklon kıvrımları, cephe hatları, iklim nemi uyumu ve ülke/kıta ölçeği detayı!)
float sample_orbital_cloud(vec3 p_cl, float abs_lat, float moisture, float detail_vis, float fine_vis) {
    // 3B alan bükümü: alize/batı rüzgarları ve siklonik cephe kıvrımları oluşturur
    vec3 w = vec3(
        shared_fbm3(p_cl * 3.1 + vec3(4.1, -2.3, 1.7), 3) - 0.5,
        shared_fbm3(p_cl * 3.1 + vec3(-3.7, 5.2, -1.9), 3) - 0.5,
        shared_fbm3(p_cl * 3.1 + vec3(1.5, -4.8, 3.3), 3) - 0.5
    ) * 0.42;
    vec3 pw = p_cl + w;

    // Makro kıta/okyanus cephe bulutları (uzaydan net siklon ve cephe şeritleri)
    float macro = shared_fbm3(pw * 5.2 + vec3(2.3, -1.7, 5.1), 4);
    // Kıta / ülke ölçeği (15..400 km) kırıklı kümülüs kümeleri
    float mid = (detail_vis > 0.01)
        ? shared_fbm3(pw * 19.0 + vec3(-6.2, 3.4, 8.1), 3)
        : 0.5;
    float fine = (fine_vis > 0.01)
        ? shared_fbm3(pw * 56.0 + vec3(11.3, -7.5, 2.9), 2)
        : 0.5;

    // Gerçek Dünya iklim kuşakları: Ekvator (ITCZ) ve orta enlem fırtına kuşağı daha bulutlu, kurak çöller daha açık!
    float itcz = exp(-pow(abs_lat / 0.16, 2.0)) * 0.06;
    float storm_belt = exp(-pow((abs_lat - 0.68) / 0.18, 2.0)) * 0.07;
    float humid_bias = (moisture - 0.48) * 0.12;

    float d = macro + (mid - 0.52) * 0.38 * detail_vis + (fine - 0.52) * 0.28 * fine_vis + itcz + storm_belt + humid_bias;
    return smoothstep(0.52, 0.77, d);
}

// 512x256 3B Birim-Küre Gezegen Atlası bilinear örneklemesi (0 kutup şeridi, 0 dikiş!)
vec4 sample_planet_atlas_3d(vec3 p_world) {
    const float PI = 3.14159265;
    const float TWO_PI = 6.2831853;
    float lon = atan(p_world.z, p_world.x);
    float lat = asin(clamp(p_world.y, -1.0, 1.0));
    float u = fract(lon / TWO_PI + 0.5);
    float v = clamp(0.5 - lat / PI, 0.0, 1.0);
    float fx = u * 512.0 - 0.5;
    float fy = v * 256.0 - 0.5;
    int x0 = int(floor(fx)) & 511;
    int x1 = (x0 + 1) & 511;
    int y0 = clamp(int(floor(fy)), 0, 255);
    int y1 = min(y0 + 1, 255);
    float tx = fract(fx);
    float ty = clamp(fy - floor(fy), 0.0, 1.0);
    vec4 a00 = atlas_data[y0 * 512 + x0];
    vec4 a10 = atlas_data[y0 * 512 + x1];
    vec4 a01 = atlas_data[y1 * 512 + x0];
    vec4 a11 = atlas_data[y1 * 512 + x1];
    return mix(mix(a00, a10, tx), mix(a01, a11, tx), ty);
}

// 3B birim-küre noktası `p_world` için iklim (abs_lat, temp, moisture, raw_lat)
vec4 sample_planet_climate_3d(vec3 p_world, vec4 at, float h_m) {
    float raw_lat = clamp(p_world.y, -1.0, 1.0); // +1 Kuzey Kutbu, 0 Ekvator, -1 Güney Kutbu
    float abs_lat = abs(raw_lat);
    float alt_above = max(h_m - 64.0, 0.0);
    float temp = clamp(at.z - alt_above / 2600.0, 0.0, 1.0);
    return vec4(abs_lat, temp, at.w, raw_lat);
}

// 3B birim-küre noktası `p_world` için tektonik yükseklik + sıradağ detayı (gerçek 3B gürültü: 0 kenar uzaması, 0 kutup bozulması!)
vec2 sample_unified_planet_3d(vec3 p_world, out vec4 out_at) {
    out_at = sample_planet_atlas_3d(p_world);
    float close_vis = smoothstep(550000.0, 45000.0, scene.cam_pos_time.y);
    float coast_break = (shared_fbm3(p_world * 22.0 + vec3(3.1, -5.7, 1.9), 3) - 0.5) * 16.0 * mix(0.35, 1.0, close_vis);
    float base_e = out_at.x + coast_break;
    float land_mask = clamp((base_e - 62.0) / 18.0, 0.0, 1.0);
    float alpine_h = 0.0;
    if (out_at.y > 0.01 && land_mask > 0.001) {
        float mid_vis = smoothstep(1200000.0, 180000.0, scene.cam_pos_time.y);
        float macro_mtn = clamp((shared_fbm3(p_world * 28.0 + vec3(1.7, -2.3, 4.1), 3) - 0.25) / 0.50, 0.0, 1.0);
        float fine_mtn = (mid_vis > 0.01)
            ? clamp((shared_ridged3(p_world * 85.0 + vec3(4.1, -2.7, -3.5), 3) - 0.22) / 0.56, 0.0, 1.0)
            : macro_mtn;
        float m_blend = mix(macro_mtn, fine_mtn, mid_vis);
        alpine_h = (pow(macro_mtn, 1.15) * 1050.0 + pow(m_blend, 1.3) * 1350.0) * out_at.y * land_mask;
    }
    return vec2(base_e + alpine_h, out_at.y);
}

vec3 aces_tonemap(vec3 x) {
    const float a = 2.51;
    const float b = 0.03;
    const float c = 2.43;
    const float d = 0.59;
    const float e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), 0.0, 1.0);
}

void main() {
    if (pc.mode_pad.x < 0.5) {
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
        float night_t = smoothstep(0.14, -0.14, sun_dir.y);
        // İrtifa arttıkça atmosfer incelir, gökyüzü derin uzaya döner (8 km -> 55 km)
        float space_t = smoothstep(8000.0, 55000.0, cam_y);
        float atmo_vis = 1.0 - space_t;

        float up_t = clamp(rd.y, 0.0, 1.0);
        float sdot_raw = dot(rd, sun_dir);
        float sdot_pos = max(sdot_raw, 0.0);
        vec3 horizon_base = clamp(scene.fog_color_density.xyz, 0.0, 1.0) * atmo_vis;
        // Altın saat (gün doğumu / gün batımı) Rayleigh + Mie ufuk saçılımı + Venüs Kuşağı
        vec3 golden_hor = mix(vec3(1.00, 0.50, 0.22), vec3(0.62, 0.36, 0.52), smoothstep(0.35, -0.45, sdot_raw));
        vec3 horizon = mix(horizon_base, mix(horizon_base, golden_hor, 0.62), sunset_t * atmo_vis);
        vec3 zenith_day = vec3(0.13, 0.33, 0.74);
        vec3 zenith_sunset = vec3(0.14, 0.22, 0.54);
        vec3 zenith_night = vec3(0.002, 0.005, 0.016);
        vec3 zenith = mix(zenith_night, mix(zenith_day, zenith_sunset, sunset_t), day_t * atmo_vis);

        vec3 col = mix(horizon, zenith, pow(up_t, 0.50));
        // Ufka yakın ince Mie atmosfer parıltısı (gün batımında sıcak kehribar, gündüz ferah gök mavisi)
        float hor_band = pow(1.0 - up_t, 5.0) * atmo_vis;
        vec3 mie_band = mix(vec3(0.45, 0.68, 0.96), vec3(1.0, 0.56, 0.26), sunset_t);
        col += mie_band * hor_band * (0.14 + 0.38 * pow(sdot_pos, 2.2)) * day_t;
        if (rd.y < 0.0) {
            vec3 ground_fog = mix(vec3(0.002, 0.004, 0.010), vec3(0.18, 0.21, 0.29), day_t * atmo_vis);
            col = mix(horizon * 0.90, ground_fog, clamp(-rd.y * 2.5, 0.0, 1.0));
        }
        float precip_overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0) * atmo_vis;
        if (precip_overcast > 0.01) {
            vec3 storm_sky = mix(vec3(0.022, 0.028, 0.042), vec3(0.26, 0.29, 0.34), day_t);
            col = mix(col, storm_sky, precip_overcast * 0.68);
        }
        if (scene.wind_params.w > 0.001) {
            col += vec3(0.55, 0.72, 1.0) * scene.wind_params.w * 0.75 * atmo_vis;
        }

        // Yıldızlar + Samanyolu: gece veya yüksek uzay irtifasında görünür (gezegenden ÖNCE çizilir -> gezegen arkadaki yıldızları tamamen örter!)
        float star_vis = max(night_t * smoothstep(0.0, 0.22, rd.y), space_t);
        if (star_vis > 0.01) {
            vec3 stars = star_layer(rd, 135.0, time)
                + star_layer(rd, 240.0, time) * 0.68
                + star_layer(rd, 360.0, time) * 0.42;
            float mw_band = exp(-pow(abs(dot(rd, normalize(vec3(0.42, 0.36, 0.83)))), 1.6) * 14.0);
            float mw_noise = fbm_cloud(rd.xz / (abs(rd.y) + 0.35) * 2.4 + vec2(3.1, -1.7));
            float mw_dust = smoothstep(0.42, 0.72, fbm_cloud(rd.xz / (abs(rd.y) + 0.35) * 5.2 + vec2(-2.4, 4.8)));
            vec3 mw_col = mix(vec3(0.09, 0.13, 0.25), vec3(0.16, 0.17, 0.28), mw_dust);
            vec3 milky_way = mw_col * mw_band * smoothstep(0.30, 0.78, mw_noise) * 0.62;
            col += (stars + milky_way) * star_vis;
        }

        // Küresel gezegen ufuk eğimi (2..8 km irtifada güneş/ayın yatay çizgide kesilmesini önler)
        float hor_dip = -sqrt(2.0 * max(cam_y - 64.0, 0.0) / 1737400.0);

        // Güneş diski + korona (gezegenden ÖNCE çizilir -> gezegenin arkasındayken içinden geçmez, gerçek tutulma oluşturur!)
        float sun_vis = max(smoothstep(-0.08, 0.04, sun_dir.y) * smoothstep(hor_dip - 0.02, hor_dip + 0.02, rd.y), space_t);
        if (sun_vis > 0.001) {
            float sdot = max(dot(rd, sun_dir), 0.0);
            float halo_att = mix(1.0, 0.20, precip_overcast);
            float disk_att = mix(1.0, 0.05, smoothstep(0.12, 0.88, precip_overcast));
            vec3 sun_halo = mix(vec3(1.0, 0.76, 0.46), vec3(1.0, 0.46, 0.20), sunset_t);
            // Atmosferde geniş saçılım, uzay boşluğunda keskin dar güneş koronası
            col += sun_halo * pow(sdot, 5.5) * mix(0.50, 0.05, space_t) * sun_vis * halo_att;
            col += vec3(1.0, 0.88, 0.66) * pow(sdot, 42.0) * mix(0.68, 0.28, space_t) * sun_vis * disk_att;
            // Keskin güneş diski (zoom yapınca net yuvarlak yıldız!)
            float sun_disk = smoothstep(0.9990, 0.99945, sdot);
            col += vec3(1.0, 0.97, 0.88) * sun_disk * 6.5 * sun_vis * disk_att;
        }

        // Ay diski + krater dokusu + serin gümüş gece halesi (gezegenden ÖNCE çizilir -> gezegen arkadaki ayı örter!)
        float moon_vis = max(smoothstep(-0.06, 0.06, moon_dir.y) * smoothstep(hor_dip - 0.02, hor_dip + 0.02, rd.y), space_t);
        if (moon_vis > 0.001) {
            float mdot = max(dot(rd, moon_dir), 0.0);
            float moon_att = mix(1.0, 0.14, smoothstep(0.15, 0.88, precip_overcast));
            col += vec3(0.30, 0.45, 0.72) * pow(mdot, 9.0) * mix(0.28, 0.04, space_t) * moon_vis * moon_att;
            col += vec3(0.72, 0.82, 0.98) * pow(mdot, 96.0) * 0.50 * moon_vis * moon_att;
            float moon_disk = smoothstep(0.99925, 0.99955, mdot);
            if (moon_disk > 0.001) {
                float maria = fbm_cloud(rd.xy * 42.0 + rd.z * 19.0);
                vec3 moon_col = mix(vec3(0.72, 0.78, 0.88), vec3(0.96, 0.98, 1.00), smoothstep(0.35, 0.72, maria));
                col = mix(col, moon_col * 2.1, moon_disk * moon_vis * moon_att);
            }
        }

        // Ay boyutlu küre gezegen ufku & yörünge görünümü (R = 1,737.4 km, R=1 birimleştirilmiş + iptal-hatasız ışın-küre kesişimi!)
        const float PLANET_R = 1737400.0;
        const float INV_R = 1.0 / PLANET_R;
        const float OCEAN_ALT = 64.0;
        const float ATMO_ALT = 48000.0;
        float r_cam = 1.0 + cam_y * INV_R;
        float b_p = r_cam * rd.y;
        float c_atmo = ((cam_y - ATMO_ALT) * INV_R) * (2.0 + (cam_y + ATMO_ALT) * INV_R);
        float disc_atmo = b_p * b_p - c_atmo;
        float c_surf = ((cam_y - OCEAN_ALT) * INV_R) * (2.0 + (cam_y + OCEAN_ALT) * INV_R);
        float disc_surf = b_p * b_p - c_surf;

        if (cam_y > 450.0 && disc_atmo > 0.0) {
            float t_a0_u = max(0.0, -b_p - sqrt(disc_atmo));
            float t_a1_u = -b_p + sqrt(disc_atmo);
            if (t_a1_u > 0.0) {
                float orb_vis = smoothstep(450.0, 4200.0, cam_y);
                if (disc_surf > 0.0) {
                    float t_hit_u = -b_p - sqrt(disc_surf);
                    if (t_hit_u > 0.0) {
                        float t_hit = t_hit_u * PLANET_R;
                        // GERÇEK 3B BİRİM-KÜRE PROJEKSİYONU (P_cam, East, South):
                        // Kutup noktaları tek bir 3B nokta (0, ±1, 0) olduğu için yatay beyaz şerit ve kutup büzülmesi 0!
                        vec3 hit_unit = vec3(0.0, r_cam, 0.0) + rd * t_hit_u;
                        vec3 n_p = normalize(hit_unit);
                        float ndotl_p = dot(n_p, sun_dir);
                        float lit_p = smoothstep(-0.08, 0.22, ndotl_p);

                        float lon_c = scene.cam_pos_time.x * INV_R;
                        float lat_c = asin(clamp(sin((680000.0 - scene.cam_pos_time.z) * INV_R), -0.9999, 0.9999));
                        float c_lat = cos(lat_c);
                        float s_lat = sin(lat_c);
                        float c_lon = cos(lon_c);
                        float s_lon = sin(lon_c);
                        vec3 p_cam = vec3(c_lat * c_lon, s_lat, c_lat * s_lon);
                        vec3 east_v = vec3(-s_lon, 0.0, c_lon);
                        vec3 south_v = vec3(s_lat * c_lon, -c_lat, s_lat * s_lon);

                        vec3 p_world = normalize(n_p.y * p_cam + n_p.x * east_v + n_p.z * south_v);
                        vec4 at_c;
                        vec2 hc = sample_unified_planet_3d(p_world, at_c);
                        float h_m = hc.x;

                        // Küre üzerinde 3B teğet rölyef türevi (ekvatorda da kutupta da aynı temiz dağ gölgesi!)
                        float ang_eps = clamp(t_hit * 0.0032 * INV_R, 0.00012, 0.0038);
                        vec3 ref_axis = (abs(n_p.z) < 0.9) ? vec3(0.0, 0.0, 1.0) : vec3(1.0, 0.0, 0.0);
                        vec3 loc_t1 = normalize(cross(ref_axis, n_p));
                        vec3 loc_t2 = cross(n_p, loc_t1);
                        vec3 w_t1 = normalize(loc_t1.y * p_cam + loc_t1.x * east_v + loc_t1.z * south_v);
                        vec3 w_t2 = normalize(loc_t2.y * p_cam + loc_t2.x * east_v + loc_t2.z * south_v);
                        vec4 dummy_at;
                        float h_t1 = sample_unified_planet_3d(normalize(p_world + w_t1 * ang_eps), dummy_at).x;
                        float h_t2 = sample_unified_planet_3d(normalize(p_world + w_t2 * ang_eps), dummy_at).x;
                        float eps_m = ang_eps * PLANET_R;
                        float dh1 = (h_t1 - h_m) / eps_m;
                        float dh2 = (h_t2 - h_m) / eps_m;
                        float relief_boost = mix(1.6, 5.2, smoothstep(50000.0, 1400000.0, cam_y));
                        vec3 n_mtn = normalize(n_p - loc_t1 * (dh1 * relief_boost) - loc_t2 * (dh2 * relief_boost));
                        float ndotl_mtn = max(dot(n_mtn, sun_dir), 0.0);

                        // Dünya benzeri 3B enlem, iklim ve biyomlar (dairesel kutup buzulları, deniz buzu, tundra, tayga, ılıman, savan, çöl, yağmur ormanı!)
                        vec4 clim = sample_planet_climate_3d(p_world, at_c, h_m);
                        float abs_lat = clim.x;
                        float temp = clim.y;
                        float moisture = clim.z;

                        float is_land = smoothstep(62.5, 64.8, h_m);
                        // Okyanuslar: ekvatorda turkuaz resif sığlıkları, orta enlemlerde derin lacivert, kutuplarda dairesel deniz buzu!
                        float trop_ocean = smoothstep(0.45, 0.12, abs_lat);
                        vec3 ocean_deep = mix(vec3(0.010, 0.045, 0.155), vec3(0.012, 0.068, 0.185), trop_ocean);
                        vec3 ocean_shal = mix(vec3(0.032, 0.165, 0.29), vec3(0.045, 0.34, 0.38), trop_ocean);
                        vec3 ocean_col = mix(ocean_deep, ocean_shal, smoothstep(32.0, 63.0, h_m));
                        float sea_ice = smoothstep(0.945, 0.980, abs_lat);
                        ocean_col = mix(ocean_col, vec3(0.84, 0.90, 0.96), sea_ice);

                        float desert_t = smoothstep(0.42, 0.22, moisture) * smoothstep(0.36, 0.56, temp);
                        float savanna_t = smoothstep(0.50, 0.32, moisture) * smoothstep(0.40, 0.62, temp);
                        float jungle_t = smoothstep(0.48, 0.68, moisture) * smoothstep(0.58, 0.78, temp);
                        float taiga_t = smoothstep(0.36, 0.20, temp);
                        float tundra_t = smoothstep(0.22, 0.13, temp);
                        float snow_t = smoothstep(0.15, 0.08, temp);

                        vec3 land_col = vec3(0.16, 0.32, 0.10); // ılıman yeşil ova
                        land_col = mix(land_col, vec3(0.06, 0.24, 0.07), jungle_t); // ekvator yağmur ormanı
                        land_col = mix(land_col, vec3(0.46, 0.43, 0.20), savanna_t * 0.75); // savan / step
                        land_col = mix(land_col, vec3(0.78, 0.66, 0.42), desert_t); // Sahra altın çölü
                        land_col = mix(land_col, vec3(0.11, 0.21, 0.12), taiga_t); // kuzey tayga
                        land_col = mix(land_col, vec3(0.34, 0.31, 0.24), tundra_t); // arktik tundra

                        // Kıyı kumsalı (kutup dışı)
                        float beach_t = smoothstep(71.0, 64.5, h_m) * smoothstep(0.72, 0.58, abs_lat);
                        land_col = mix(land_col, vec3(0.76, 0.68, 0.49), beach_t);

                        // Dağ kayaları (çöl kuşağında kızıl kumtaşı, diğer yerlerde Alp graniti)
                        vec3 rock_col = mix(vec3(0.35, 0.32, 0.28), vec3(0.58, 0.36, 0.24), desert_t);
                        land_col = mix(land_col, rock_col, smoothstep(420.0, 680.0, h_m));
                        // Kutup buzulları + yüksek Alp kar zirveleri
                        land_col = mix(land_col, vec3(0.91, 0.94, 0.98), snow_t);
                        vec3 surf_albedo = mix(ocean_col, land_col, is_land);

                        // Gerçekçi çok-ölçekli 3B gezegen bulut örtüsü + kıta/ülke üzerine düşen gerçek bulut gölgesi!
                        // 12 km (ülke) -> 200 km (kıta) -> 2.600 km (tam küre) kesintisiz görünür!
                        float orb_cl_vis = max(
                            smoothstep(9000.0, 32000.0, cam_y),
                            smoothstep(18000.0, 48000.0, t_hit) * smoothstep(2500.0, 12000.0, cam_y)
                        );
                        float cl_mask = 0.0;
                        vec3 cl_col = vec3(0.0);
                        if (orb_cl_vis > 0.005) {
                            float c_ang = time * 0.0014;
                            float cc = cos(c_ang), cs = sin(c_ang);
                            vec3 p_cl = vec3(p_world.x * cc - p_world.z * cs, p_world.y, p_world.x * cs + p_world.z * cc);

                            float detail_vis = smoothstep(2200000.0, 180000.0, cam_y);
                            float fine_vis = smoothstep(320000.0, 35000.0, cam_y);
                            float raw_cl = sample_orbital_cloud(p_cl, abs_lat, moisture, detail_vis, fine_vis);
                            cl_mask = clamp(raw_cl * 0.86, 0.0, 0.90) * orb_cl_vis;

                            // Bulutun kıta/okyanus yüzeyine düşürdüğü 3B gölge (ISS fotoğraflarındaki derinlik hissi!)
                            vec3 sun_w = normalize(sun_dir.y * p_cam + sun_dir.x * east_v + sun_dir.z * south_v);
                            vec3 sun_w_rot = vec3(sun_w.x * cc - sun_w.z * cs, sun_w.y, sun_w.x * cs + sun_w.z * cc);
                            float sh_off = mix(0.0022, 0.0046, smoothstep(50000.0, 1200000.0, cam_y));
                            float sh_cl = sample_orbital_cloud(normalize(p_cl + sun_w_rot * sh_off), abs_lat, moisture, detail_vis * 0.5, 0.0);
                            float ground_sh = mix(1.0, 0.44, clamp(sh_cl * 0.85, 0.0, 1.0) * orb_cl_vis * lit_p);
                            surf_albedo *= ground_sh;

                            // Bulutun kendi güneş/günbatımı aydınlatması (dağ normalinden bağımsız pürüzsüz küre ışığı!)
                            float cl_ndotl = max(ndotl_p, 0.0);
                            vec3 cl_tint = mix(vec3(1.0, 0.99, 0.98), vec3(1.0, 0.62, 0.36), smoothstep(0.24, -0.02, ndotl_p));
                            cl_col = cl_tint * (0.04 + 1.06 * pow(cl_ndotl, 0.85));
                        }

                        vec3 h_vec = normalize(sun_dir - rd);
                        float is_ocean = (1.0 - is_land) * (1.0 - sea_ice);
                        float spec_o = pow(max(dot(n_p, h_vec), 0.0), 42.0) * is_ocean * (1.0 - cl_mask) * lit_p;
                        float rim = pow(1.0 - max(dot(n_p, -rd), 0.0), 2.8);
                        vec3 atmo_limb = mix(vec3(0.20, 0.50, 1.0), vec3(0.98, 0.50, 0.22), smoothstep(0.20, -0.06, ndotl_p)) * rim * lit_p;

                        vec3 ground_lit = surf_albedo * (0.03 + 1.08 * ndotl_mtn) + vec3(0.88, 0.92, 1.0) * spec_o * 0.55;
                        vec3 planet_col = mix(ground_lit, cl_col, cl_mask) + atmo_limb * 1.25;
                        float dist_haze = (1.0 - exp(-t_hit * 0.000012)) * atmo_vis * (1.0 - smoothstep(4000.0, 24000.0, cam_y));
                        planet_col = mix(planet_col, horizon, clamp(dist_haze, 0.0, 0.52));
                        col = mix(col, planet_col, orb_vis);
                    }
                } else if (t_a1_u > t_a0_u) {
                    // Gezegen kenarını saran parlayan mavi atmosfer halesi
                    vec3 mid_unit = vec3(0.0, r_cam, 0.0) + rd * (0.5 * (t_a0_u + t_a1_u));
                    float alt_mid = max(length(mid_unit) - 1.0, 0.0) * PLANET_R;
                    float halo = exp(-alt_mid / 14000.0) * smoothstep(0.0, 220000.0, (t_a1_u - t_a0_u) * PLANET_R);
                    vec3 n_m = normalize(mid_unit);
                    float sun_lit = smoothstep(-0.20, 0.28, dot(n_m, sun_dir));
                    col += vec3(0.24, 0.58, 1.0) * halo * sun_lit * orb_vis * 1.10;
                }
            }
        }

        // Yüksek İrtifa Gerçek Troposfer Üstü Sirüs Bulutları: 9.2 km (sirrostratus) & 10.6 km (buz kristali sirüs)!
        // Çift yönlü: hem yerden yukarı bakarken hem 10+ km irtifada aşağı bakarken görünür, jet-stream hızında akar.
        if (cam_y < 28000.0) {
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

        col = aces_tonemap(col * 1.05);
        col = pow(col, vec3(1.0 / 2.2));
        out_color = vec4(col, 1.0);
        return;
    }

    // HUD + Nisangah veya ESC Duraklatma/Ayarlar Menusu katmani (alpha harmanlamali)
    ivec2 pixel = ivec2(gl_FragCoord.xy);
    ivec2 img_size = ivec2(scene.screen_hud_params.xy);
    bool menu_open = (pc.mode_pad.y > 0.5);

    if (menu_open) {
        ivec2 origin = (img_size - ivec2(512, 480)) / 2;
        ivec2 lp = pixel - origin;
        vec2 half_sz = vec2(256.0, 240.0);
        vec2 q = abs(vec2(lp) + 0.5 - half_sz) - (half_sz - vec2(10.0));
        float panel_sdf = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - 10.0;

        if (lp.x >= 0 && lp.x < 512 && lp.y >= 0 && lp.y < 480 && panel_sdf <= 0.0) {
            uint idx = uint(lp.y * 512 + lp.x);
            uint code = (hud_data[idx >> 2u] >> ((idx & 3u) * 8u)) & 0xFFu;
            float vy = float(lp.y) / 480.0;
            if (code == 1u) {
                vec3 top_bg = vec3(0.075, 0.105, 0.175);
                vec3 bot_bg = vec3(0.038, 0.052, 0.095);
                out_color = vec4(mix(top_bg, bot_bg, vy), 0.94);
                return;
            } else if (code == 2u) {
                out_color = vec4(0.01, 0.02, 0.04, 0.90);
                return;
            } else if (code == 3u) {
                out_color = vec4(0.95, 0.97, 1.00, 1.0);
                return;
            } else if (code == 4u) {
                out_color = vec4(1.00, 0.84, 0.40, 1.0);
                return;
            } else if (code == 5u) {
                out_color = vec4(0.42, 0.95, 0.58, 1.0);
                return;
            } else if (code == 6u) {
                vec3 btn_col = mix(vec3(0.14, 0.19, 0.29), vec3(0.09, 0.13, 0.21), vy);
                out_color = vec4(btn_col, 0.96);
                return;
            } else if (code == 7u) {
                vec3 hov_col = mix(vec3(0.24, 0.36, 0.56), vec3(0.16, 0.25, 0.42), vy);
                out_color = vec4(hov_col, 0.99);
                return;
            } else if (code == 8u) {
                out_color = vec4(0.96, 0.80, 0.42, 0.92);
                return;
            } else if (code == 9u) {
                out_color = vec4(0.98, 0.38, 0.36, 1.0);
                return;
            } else if (code == 10u) {
                vec3 hdr = mix(vec3(0.11, 0.16, 0.27), vec3(0.07, 0.10, 0.18), float(lp.y) / 56.0);
                out_color = vec4(hdr, 0.97);
                return;
            } else if (code == 11u) {
                out_color = vec4(0.32, 0.88, 0.98, 1.0);
                return;
            } else if (code == 12u) {
                out_color = vec4(0.62, 0.70, 0.82, 1.0);
                return;
            } else if (code == 13u) {
                out_color = vec4(0.04, 0.06, 0.10, 0.98);
                return;
            } else if (code >= 16u && code <= 35u) {
                // 2B Dünya Haritası (M tuşu + 4 Aşamalı Oluşum) kartografik & tektonik palet
                const vec3 MAP_PAL[20] = vec3[20](
                    vec3(0.03, 0.11, 0.30), // 16: Derin okyanus
                    vec3(0.06, 0.24, 0.44), // 17: Sığ kıta sahanlığı
                    vec3(0.09, 0.46, 0.54), // 18: Tropikal turkuaz resif
                    vec3(0.76, 0.86, 0.95), // 19: Kutup deniz buzu
                    vec3(0.94, 0.96, 1.00), // 20: Kutup buzulu / kar
                    vec3(0.42, 0.39, 0.31), // 21: Arktik tundra
                    vec3(0.14, 0.29, 0.16), // 22: Kuzey tayga
                    vec3(0.20, 0.44, 0.15), // 23: Ilıman orman / ova
                    vec3(0.08, 0.34, 0.10), // 24: Ekvator yağmur ormanı
                    vec3(0.56, 0.52, 0.24), // 25: Savan / step
                    vec3(0.84, 0.72, 0.46), // 26: Altın çöl / kumsal
                    vec3(0.66, 0.40, 0.25), // 27: Kızıl çöl kanyonu
                    vec3(0.46, 0.43, 0.40), // 28: Alp kayalık dağ
                    vec3(0.32, 0.42, 0.56), // 29: Enlem / Ekvator ızgara çizgisi
                    vec3(0.98, 0.22, 0.14), // 30: Şiddetli çarpışma / deprem fay hattı (kırmızı)
                    vec3(0.98, 0.62, 0.16), // 31: Orta fay / sıcak ekvator (turuncu)
                    vec3(0.18, 0.82, 0.96), // 32: Ayrılan rift / soğuk-nemli (camgöbeği)
                    vec3(0.22, 0.26, 0.38), // 33: Okyanusal levha (koyu arduvaz)
                    vec3(0.36, 0.42, 0.34), // 34: Kıtasal levha (zeytin-gri)
                    vec3(0.68, 0.26, 0.78)  // 35: Yüksek volkanik / aşırı nem (mor)
                );
                out_color = vec4(MAP_PAL[code - 16u], 1.0);
                return;
            }
        }
        // Panel dışı yumuşak dış gölge + vinyet karartması
        float shadow = exp(-max(panel_sdf, 0.0) * 0.09) * 0.45;
        vec2 uv_scr = vec2(pixel) / vec2(img_size);
        float vig = length(uv_scr - 0.5) * 0.45;
        out_color = vec4(0.015, 0.025, 0.055, clamp(0.42 + shadow + vig, 0.0, 0.88));
        return;
    }

    // Ekran ortasinda ince nisangah (+)
    ivec2 center = img_size / 2;
    ivec2 d = abs(pixel - center);
    bool on_cross = ((d.x <= 8 && d.x >= 2 && d.y == 0) || (d.y <= 8 && d.y >= 2 && d.x == 0));
    bool on_outline = ((d.x <= 9 && d.x >= 1 && d.y == 1) || (d.y <= 9 && d.y >= 1 && d.x == 1));
    if (on_cross) {
        out_color = vec4(1.0, 1.0, 1.0, 0.85);
        return;
    }
    if (on_outline) {
        out_color = vec4(0.0, 0.0, 0.0, 0.65);
        return;
    }

    if (scene.screen_hud_params.z > 0.5 && pixel.x < 512 && pixel.y < 176) {
        uint idx = uint(pixel.y * 512 + pixel.x);
        uint code = (hud_data[idx >> 2u] >> ((idx & 3u) * 8u)) & 0xFFu;
        if (code == 1u) {
            out_color = vec4(0.0, 0.0, 0.0, 0.68);
            return;
        } else if (code == 2u) {
            out_color = vec4(0.0, 0.0, 0.0, 0.90);
            return;
        } else if (code == 3u) {
            out_color = vec4(0.96, 0.98, 1.00, 1.0);
            return;
        } else if (code == 4u) {
            out_color = vec4(1.00, 0.88, 0.45, 1.0);
            return;
        } else if (code == 5u) {
            out_color = vec4(0.55, 1.00, 0.62, 1.0);
            return;
        }
    }

    // 3B Küpçüklü (Vokselize) İşlem Hacmi Önizlemesi (12.5 cm .. 5.0 m, pürüzsüz değil gerçek voksel küre!)
    if (scene.brush_sphere.w > 0.01) {
        vec2 ndc = v_uv * 2.0 - 1.0;
        vec4 p_far = scene.inv_view_proj * vec4(ndc, 0.5, 1.0);
        vec3 rd = normalize(p_far.xyz / p_far.w);
        vec3 C_rel = scene.brush_sphere.xyz;
        float R = scene.brush_sphere.w;
        float v_sz = (R <= 1.6) ? 0.125 : 0.25;
        float R_bound = R + v_sz * 1.1;
        float b = dot(rd, C_rel);
        float c = dot(C_rel, C_rel) - R_bound * R_bound;
        float disc = b * b - c;
        if (disc >= 0.0) {
            float sq = sqrt(disc);
            float t_enter = max(b - sq, 0.05);
            float t_exit = b + sq;
            if (t_exit > t_enter) {
                vec3 cam_w = scene.cam_pos_time.xyz;
                vec3 C_w = cam_w + C_rel;
                vec3 p_start = (cam_w + rd * (t_enter + 0.001)) / v_sz;
                vec3 C_vox = C_w / v_sz;
                float R_vox = R / v_sz;

                vec3 safe_rd = vec3(
                    abs(rd.x) < 1e-5 ? (rd.x >= 0.0 ? 1e-5 : -1e-5) : rd.x,
                    abs(rd.y) < 1e-5 ? (rd.y >= 0.0 ? 1e-5 : -1e-5) : rd.y,
                    abs(rd.z) < 1e-5 ? (rd.z >= 0.0 ? 1e-5 : -1e-5) : rd.z
                );
                vec3 inv_rd = 1.0 / safe_rd;
                ivec3 cell = ivec3(floor(p_start));
                ivec3 step_i = ivec3(sign(safe_rd));
                vec3 t_delta = abs(inv_rd);
                vec3 next_b = vec3(cell) + max(vec3(step_i), vec3(0.0));
                vec3 t_max = (next_b - p_start) * inv_rd;
                float t_cur = 0.0;
                vec3 hit_n = -rd;
                bool hit_vox = false;

                for (int s = 0; s < 56; ++s) {
                    vec3 d_c = (vec3(cell) + 0.5) - C_vox;
                    if (dot(d_c, d_c) <= R_vox * R_vox) {
                        hit_vox = true;
                        break;
                    }
                    if (t_enter + t_cur * v_sz > t_exit) {
                        break;
                    }
                    if (t_max.x < t_max.y) {
                        if (t_max.x < t_max.z) {
                            t_cur = t_max.x;
                            t_max.x += t_delta.x;
                            cell.x += step_i.x;
                            hit_n = vec3(-float(step_i.x), 0.0, 0.0);
                        } else {
                            t_cur = t_max.z;
                            t_max.z += t_delta.z;
                            cell.z += step_i.z;
                            hit_n = vec3(0.0, 0.0, -float(step_i.z));
                        }
                    } else {
                        if (t_max.y < t_max.z) {
                            t_cur = t_max.y;
                            t_max.y += t_delta.y;
                            cell.y += step_i.y;
                            hit_n = vec3(0.0, -float(step_i.y), 0.0);
                        } else {
                            t_cur = t_max.z;
                            t_max.z += t_delta.z;
                            cell.z += step_i.z;
                            hit_n = vec3(0.0, 0.0, -float(step_i.z));
                        }
                    }
                }

                if (hit_vox) {
                    vec3 hit_p = p_start + rd * t_cur;
                    vec3 f_uv = fract(hit_p);
                    float edge_x = min(f_uv.x, 1.0 - f_uv.x);
                    float edge_y = min(f_uv.y, 1.0 - f_uv.y);
                    float edge_z = min(f_uv.z, 1.0 - f_uv.z);
                    float min_e = (abs(hit_n.x) > 0.5) ? min(edge_y, edge_z)
                                : ((abs(hit_n.y) > 0.5) ? min(edge_x, edge_z) : min(edge_x, edge_y));
                    float wire = smoothstep(0.11, 0.02, min_e);
                    float shade = 0.58 + 0.42 * abs(hit_n.y) + 0.16 * hit_n.x;
                    vec3 col = mix(vec3(0.16, 0.82, 1.0) * shade, vec3(0.95, 0.99, 1.0), wire);
                    float alpha = clamp(0.14 + wire * 0.58, 0.0, 0.76);
                    out_color = vec4(col, alpha);
                    return;
                }
            }
        }
    }

    discard;
}
