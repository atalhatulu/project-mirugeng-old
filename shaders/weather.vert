#version 460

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
    vec4 weather_params; // x: rain, y: snow, z: wetness, w: snow_cover
    vec4 wind_params;    // x: wind_x, y: wind_z, z: precip_time, w: lightning_flash
} scene;

layout(push_constant) uniform WeatherPush {
    vec4 origin_scale; // kind==2: [intensity, leaf_ratio, dust_ratio, frost_ratio]
    uvec4 cascade_pad; // x: 0 = yagmur, 1 = kar, 2 = polen / toz / dusen yaprak
} pc;

layout(location = 0) out vec2 v_uv;
layout(location = 1) out float v_alpha;
layout(location = 2) flat out uint v_kind;
layout(location = 3) out vec4 v_tint;

float hash11(uint n) {
    n = (n ^ 61u) ^ (n >> 16u);
    n *= 9u;
    n = n ^ (n >> 4u);
    n *= 0x27d4eb2du;
    n = n ^ (n >> 15u);
    return float(n) / 4294967295.0;
}

void main() {
    uint kind = pc.cascade_pad.x;
    float intensity = (kind == 0u)
        ? scene.weather_params.x
        : ((kind == 1u) ? scene.weather_params.y : pc.origin_scale.x);
    vec3 cam_pos = scene.cam_pos_time.xyz;

    // Su altındayken, yüksek irtifada (ortam parçacıkları için) veya yoğunluk yoksa ekran dışı at
    bool cam_in_water = (scene.planet_seed_params.w < -0.5);
    float alt_fade = (kind == 2u) ? (1.0 - smoothstep(320.0, 660.0, cam_pos.y)) : 1.0;
    if (intensity <= 0.02 || cam_in_water || alt_fade <= 0.01) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        v_uv = vec2(0.0);
        v_alpha = 0.0;
        v_kind = kind;
        v_tint = vec4(0.0);
        return;
    }

    uint id = uint(gl_InstanceIndex);
    float r0 = hash11(id * 3u + 1u);
    float r1 = hash11(id * 3u + 2u);
    float r2 = hash11(id * 3u + 3u);
    float r3 = hash11(id * 7u + 13u);
    float r4 = hash11(id * 11u + 29u);

    // Yoğunluğa göre aktif parçacık oranını yumuşakça kırp
    if (r3 > intensity) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        v_uv = vec2(0.0);
        v_alpha = 0.0;
        v_kind = kind;
        v_tint = vec4(0.0);
        return;
    }

    bool far_layer = (kind <= 1u) && ((id & 1u) == 1u);
    vec3 box = (kind == 0u)
        ? (far_layer ? vec3(48.0, 28.0, 48.0) : vec3(24.0, 18.0, 24.0))
        : ((kind == 1u)
            ? (far_layer ? vec3(48.0, 26.0, 48.0) : vec3(24.0, 18.0, 24.0))
            : vec3(26.0, 14.0, 26.0));
    float t = scene.wind_params.z;
    vec2 wind = scene.wind_params.xy;

    vec3 vel;
    vec3 base_pos = vec3(r0, r1, r2) * box;
    bool is_leaf = false;

    if (kind == 0u) {
        // Yağmur: hızlı düşüş + rüzgarla eğilen ince yağmur çizgisi (2 derinlik katmanı)
        float fall_spd = (far_layer ? 26.0 : 28.0) + r3 * 7.0;
        vel = vec3(wind.x * 0.82, -fall_spd, wind.y * 0.82);
        v_kind = 0u;
        v_tint = vec4(far_layer ? 0.65 : 1.0, r4, 0.0, 0.0);
    } else if (kind == 1u) {
        // Kar: çift-frekanslı 3B rüzgar girdabı + yumuşak süzülüş
        float sway_x = sin(t * (1.1 + r3 * 0.8) + r0 * 14.0) * 0.85
                     + cos(t * (2.3 + r4 * 0.6) + r2 * 9.0) * 0.35;
        float sway_z = cos(t * (0.95 + r2 * 0.7) + r1 * 14.0) * 0.85
                     + sin(t * (2.1 + r0 * 0.6) + r3 * 9.0) * 0.35;
        float fall_s = (far_layer ? 1.85 : 1.55) + r3 * 0.95;
        vel = vec3(wind.x * 0.58 + sway_x, -fall_s, wind.y * 0.58 + sway_z);
        v_kind = 1u;
        v_tint = vec4(far_layer ? 0.75 : 1.0, r4, 0.0, t * (0.8 + r3 * 1.2) + r0 * 6.28);
    } else {
        // Ortam parçacıkları: rüzgarla süzülen polen, toz, buz zerresi ve düşen yapraklar
        is_leaf = (r4 < pc.origin_scale.y * 0.42);
        if (is_leaf) {
            float flutter_x = sin(t * (1.8 + r3 * 1.4) + r0 * 24.0) * 0.65;
            float flutter_z = cos(t * (1.5 + r2 * 1.3) + r1 * 24.0) * 0.65;
            float flutter_y = sin(t * 2.4 + r4 * 18.0) * 0.14;
            vel = vec3(wind.x * 0.85 + flutter_x, -0.52 - r3 * 0.35 + flutter_y, wind.y * 0.85 + flutter_z);
            v_kind = 3u;
            // Soğuk Kuzey ladin iğnesi ve ince dal parçaları (sıcak sonbahar yerine serin orman paleti)
            vec3 pine_needle = vec3(0.12, 0.24, 0.18);
            vec3 twig_bark = vec3(0.22, 0.19, 0.17);
            v_tint = vec4(mix(pine_needle, twig_bark, step(0.55, r3)), r4);
        } else {
            float drift_x = sin(t * (0.7 + r3 * 0.6) + r0 * 19.0) * 0.32;
            float drift_z = cos(t * (0.65 + r2 * 0.5) + r1 * 19.0) * 0.32;
            float lift_y = sin(t * (0.55 + r4 * 0.5) + r2 * 15.0) * 0.18 + 0.06;
            vel = vec3(wind.x * 0.52 + drift_x, lift_y, wind.y * 0.52 + drift_z);
            // Soğuk orman: çok yavaş süzülen buz/kırağı zerresi; yüksek sırtlar (y > 126 m): rüzgarla savrulan kar tozu
            float alp = pc.origin_scale.w * smoothstep(118.0, 128.0, cam_pos.y);
            if (pc.origin_scale.w > 0.5) {
                vec2 wd = (length(wind) > 0.05) ? normalize(wind) : normalize(vec2(1.0, 0.35));
                float gust = 0.5 + 0.5 * sin(t * 0.45 + r0 * 3.0 + dot(base_pos.xz, wd) * 0.05);
                vec3 slow_v = vec3(drift_x * 0.45 + wind.x * 0.12, lift_y * 0.35 - 0.03, drift_z * 0.45 + wind.y * 0.12);
                vec3 spin_v = vec3(wd.x * (2.4 + 3.0 * gust) + drift_x, -0.10 + lift_y * 0.3, wd.y * (2.4 + 3.0 * gust) + drift_z);
                vel = mix(slow_v, spin_v, alp);
            }
            v_kind = 2u;
            vec3 pollen_col = vec3(0.46, 0.40, 0.16);
            vec3 dust_col = vec3(0.38, 0.30, 0.18);
            vec3 frost_col = vec3(0.36, 0.48, 0.62);
            vec3 mote_col = mix(pollen_col, dust_col, pc.origin_scale.z);
            mote_col = mix(mote_col, frost_col, pc.origin_scale.w);
            v_tint = vec4(mote_col, r3);
        }
    }

    // Kamera etrafında toroidal sarmal (kamera-göreli koordinat!)
    vec3 world_offset = base_pos + vel * t;
    vec3 rel_pos = mod(world_offset - cam_pos + box * 0.5, box) - box * 0.5;

    // Okyanus seviyesinin altına düşürme
    if (cam_pos.y > 64.0 && cam_pos.y + rel_pos.y < 64.08) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        v_uv = vec2(0.0);
        v_alpha = 0.0;
        return;
    }

    const vec2 QUAD[6] = vec2[6](
        vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0),
        vec2(-1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)
    );
    vec2 q = QUAD[gl_VertexIndex % 6];
    v_uv = q * 0.5 + 0.5;

    // Kamera-göreli billboard eksenleri
    float rel_len = length(rel_pos);
    vec3 view_dir = (rel_len > 0.0001) ? (rel_pos / rel_len) : vec3(0.0, 0.0, 1.0);
    vec3 raw_right = cross(vec3(0.0, 1.0, 0.0), view_dir);
    float raw_right_len = length(raw_right);
    vec3 right_axis = (raw_right_len > 0.001) ? (raw_right / raw_right_len) : vec3(1.0, 0.0, 0.0);

    vec3 up_axis;
    float half_w;
    float half_h;
    if (kind == 0u) {
        float vel_len = length(vel);
        up_axis = (vel_len > 0.0001) ? (-vel / vel_len) : vec3(0.0, 1.0, 0.0);
        // Keskin mikro-voksel yağmur çubuğu (yaklaşık 1.6×14 cm dikdörtgen voksel damlası)
        half_w = far_layer ? (0.011 + r4 * 0.004) : (0.008 + r4 * 0.003);
        half_h = far_layer ? (0.14 + r3 * 0.08) : (0.09 + r3 * 0.06);
    } else if (kind == 1u) {
        // Hafif dönen mikro-voksel kar küpü (3.125..6.25 cm)
        float ang = t * (0.9 + r3 * 1.1) + r0 * 6.28;
        float ca = cos(ang), sa = sin(ang);
        vec3 base_up = normalize(cross(view_dir, right_axis));
        vec3 r_rot = right_axis * ca + base_up * sa;
        vec3 u_rot = -right_axis * sa + base_up * ca;
        right_axis = r_rot;
        up_axis = u_rot;
        float sz = far_layer ? (0.026 + r3 * 0.018) : (0.018 + r3 * 0.014);
        half_w = sz;
        half_h = sz;
    } else if (is_leaf) {
        // Savrulan ince mikro-voksel dal / ladin iğnesi (1×2.5 dikdörtgen blok)
        float ang = t * (2.0 + r3 * 1.6) + r0 * 6.28;
        float ca = cos(ang), sa = sin(ang);
        vec3 base_up = normalize(cross(view_dir, right_axis));
        vec3 r_rot = right_axis * ca + base_up * sa;
        vec3 u_rot = -right_axis * sa + base_up * ca;
        right_axis = r_rot;
        up_axis = u_rot;
        half_w = 0.036 + r3 * 0.020;
        half_h = 0.014 + r2 * 0.008;
    } else {
        // Dönen mikro-voksel kırağı / kar tozu küpü (2.5..4.5 cm)
        float ang = t * (0.7 + r4 * 0.9) + r1 * 6.28;
        float ca = cos(ang), sa = sin(ang);
        vec3 base_up = normalize(cross(view_dir, right_axis));
        vec3 r_rot = right_axis * ca + base_up * sa;
        vec3 u_rot = -right_axis * sa + base_up * ca;
        right_axis = r_rot;
        up_axis = u_rot;
        float sz = 0.015 + r3 * 0.012;
        half_w = sz;
        half_h = sz;
    }

    vec3 v_rel = rel_pos + right_axis * (q.x * half_w) + up_axis * (q.y * half_h);
    float dist = length(rel_pos);
    float max_fade_d = (kind == 2u) ? 13.0 : (far_layer ? 25.0 : 13.5);
    float start_fade_d = (kind == 2u) ? 8.0 : (far_layer ? 15.0 : 7.5);
    float near_cut = far_layer ? smoothstep(5.5, 9.5, dist) : smoothstep(1.15, 2.4, dist);
    float dist_fade = (1.0 - smoothstep(start_fade_d, max_fade_d, dist)) * near_cut;
    v_alpha = dist_fade * clamp(intensity, 0.0, 1.0) * alt_fade;
    if (kind == 2u && v_kind == 2u && pc.origin_scale.w > 0.5) {
        // Kırağı zerreleri seyrek ve yumuşakça parıldar; kar tozu daha soluk, rüzgar esintisiyle belirir
        float alp_a = smoothstep(118.0, 128.0, cam_pos.y);
        float twinkle = 0.55 + 0.45 * sin(t * (0.9 + r2 * 1.3) + r0 * 40.0);
        v_alpha *= mix(twinkle, 0.55 + 0.45 * twinkle, alp_a);
        v_tint.rgb = mix(v_tint.rgb, vec3(0.62, 0.68, 0.76), alp_a);
    }

    gl_Position = scene.view_proj * vec4(v_rel, 1.0);
}
