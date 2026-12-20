#version 460

layout(location = 0) in vec3 v_world_pos;
layout(location = 1) in vec3 v_rel_pos;
layout(location = 2) in vec3 v_normal;
layout(location = 3) in vec3 v_color;
layout(location = 4) in float v_ao;

layout(std140, set = 0, binding = 0) uniform SceneUBO {
    mat4 view_proj;
    mat4 inv_view_proj;
    mat4 light_vp[2];
    vec4 cam_pos_time;
    vec4 sun_dir_intensity;
    vec4 fog_color_density;
    vec4 screen_hud_params;
    vec4 shadow_params;
    vec4 planet_seed_params;
    vec4 brush_sphere;
    vec4 weather_params;
    vec4 wind_params;
    vec4 point_light_meta;
    vec4 point_lights_pos_rad[32];
    vec4 point_lights_col_int[32];
    vec4 point_lights_occ_a[32];
    vec4 point_lights_occ_b[32];
    vec4 cloud_params;
    vec4 gi_origin_cell;
    vec4 mirror_plane;
    vec4 rt_origin_cell;
    vec4 foliage_params;       // x: yumusak bitki modu (0=keskin A, 1=yumusak B), y: wrap diffuse, z: thin-foliage SSS, w: desaturasyon
} scene;

layout(location = 0) out vec4 out_color;

void main() {
    // Aynanın (veya su düzleminin) arkasında kalan pikselleri kesinlikle at -> arka taraf sızması 0!
    vec3 mp_n = scene.mirror_plane.xyz;
    if (dot(mp_n, mp_n) >= 0.25) {
        if (dot(v_rel_pos, normalize(mp_n)) < scene.mirror_plane.w - 0.04) {
            discard;
        }
    } else if (v_world_pos.y < 63.82) {
        discard;
    }

    if (v_ao < -1.5) {
        discard;
    }
    // Emissive ışık küreleri (v_ao < 0.0): ana sahneyle birebir aynı parlak beyaz-altın HDR parlasın!
    if (v_ao < -0.5) {
        out_color = vec4(vec3(3.15, 2.90, 2.35), 1.0);
        return;
    }

    vec3 n = normalize(v_normal);
    vec3 sun_dir = normalize(scene.sun_dir_intensity.xyz);
    bool is_day = (sun_dir.y >= 0.0);
    vec3 light_dir = is_day ? sun_dir : -sun_dir;
    float day_t = smoothstep(-0.08, 0.22, sun_dir.y);
    float sunset_t = smoothstep(-0.14, 0.08, sun_dir.y) * (1.0 - smoothstep(0.14, 0.42, sun_dir.y));

    vec3 sun_col = mix(vec3(1.00, 0.91, 0.74), vec3(1.00, 0.62, 0.30), sunset_t);
    vec3 moon_col = vec3(0.30, 0.46, 0.84);
    vec3 light_col = is_day ? sun_col : moon_col;
    float active_int = is_day
        ? scene.sun_dir_intensity.w * 0.98 * smoothstep(0.0, 0.14, sun_dir.y)
        : 0.12 * smoothstep(0.0, 0.18, -sun_dir.y);

    float ndotl = max(dot(n, light_dir), 0.0);
    float hemi = n.y * 0.5 + 0.5;
    vec3 sky_day = mix(vec3(0.30, 0.48, 0.78), vec3(0.46, 0.42, 0.54), sunset_t * 0.50);
    vec3 ground_day = mix(vec3(0.15, 0.20, 0.24), vec3(0.21, 0.19, 0.22), sunset_t * 0.40);
    vec3 sky_amb = mix(vec3(0.018, 0.032, 0.072), sky_day, day_t);
    vec3 ground_amb = mix(vec3(0.008, 0.012, 0.024), ground_day, day_t);
    vec3 ambient = mix(ground_amb, sky_amb, hemi) * mix(0.48, 0.60, day_t);

    // Doğal 3B voksel mikro-doku varyasyonu (düz plastik değil, ana sahneyle uyumlu voksel dokusu!)
    vec3 vcell = floor(v_world_pos * 16.0);
    float vhash = fract(sin(dot(vcell, vec3(127.1, 311.7, 74.7))) * 43758.5453);
    float micro_tex = mix(0.84, 1.14, vhash);
    vec3 albedo = pow(clamp(v_color, 0.0, 1.0), vec3(2.15)) * micro_tex;
    float luma = dot(albedo, vec3(0.2126, 0.7152, 0.0722));
    vec3 night_albedo = mix(albedo, vec3(luma) * vec3(0.74, 0.86, 1.15), 0.62);
    vec3 eff_albedo = mix(night_albedo, albedo, day_t);

    float ao_lin = clamp(v_ao, 0.35, 1.0);
    vec3 lit = eff_albedo * (ambient * ao_lin + light_col * active_int * ndotl * mix(0.55, 0.95, ao_lin));

    // Yakındaki nokta ışıkları (meşale / emissive ışık küreleri yansımada çevresini aydınlatsın)
    int n_pl = int(clamp(scene.point_light_meta.x, 0.0, 32.0));
    for (int li = 0; li < n_pl; ++li) {
        vec4 pr = scene.point_lights_pos_rad[li];
        vec3 to_l = pr.xyz - v_rel_pos;
        float ld2 = dot(to_l, to_l);
        if (ld2 < pr.w * pr.w && ld2 > 0.0025) {
            float ld = sqrt(ld2);
            float l_ndl = max(dot(n, to_l / ld), 0.15);
            float att = pow(1.0 - ld / pr.w, 1.8) / (1.0 + 0.18 * ld2);
            vec4 ci = scene.point_lights_col_int[li];
            lit += eff_albedo * ci.rgb * (ci.w * 0.95 * att * l_ndl);
        }
    }

    // Ana sahneyle uyumlu atmosferik mesafe sisi + bulut/gökyüzü tonu
    float dist = length(v_rel_pos);
    float fog_d = scene.fog_color_density.w;
    if (fog_d > 0.00001) {
        float fog_t = clamp(1.0 - exp(-dist * fog_d * 0.85), 0.0, 0.92);
        vec3 view_dir = v_rel_pos / max(dist, 1e-4);
        float sky_up = clamp(view_dir.y * 0.5 + 0.5, 0.0, 1.0);
        vec3 fog_sky = mix(
            pow(max(scene.fog_color_density.rgb, vec3(0.0)), vec3(2.15)),
            sky_amb * 0.85,
            sky_up * 0.45
        );
        if (scene.cloud_params.w > 0.05 && view_dir.y > 0.02) {
            vec2 cuv = (v_world_pos.xz + view_dir.xz * (180.0 / max(view_dir.y, 0.15))) * 0.0025
                + vec2(scene.cam_pos_time.w * 0.006, 0.0);
            float cn = fract(sin(dot(floor(cuv * 4.0), vec2(12.9898, 78.233))) * 43758.5453);
            float cband = smoothstep(0.45, 0.92, cn) * clamp(scene.cloud_params.w, 0.0, 1.0) * smoothstep(0.02, 0.18, view_dir.y);
            vec3 cloud_col = mix(vec3(0.08, 0.11, 0.18), mix(vec3(0.85, 0.88, 0.94), vec3(0.96, 0.68, 0.46), sunset_t), day_t);
            fog_sky = mix(fog_sky, cloud_col, cband * 0.28);
        }
        lit = mix(lit, fog_sky, fog_t);
    }

    out_color = vec4(lit, 1.0);
}
