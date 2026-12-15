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

layout(set = 0, binding = 3) uniform sampler2D depth_tex;

layout(location = 0) out vec4 out_ao_dist;

const float PI = 3.14159265;
const float HALF_PI = 1.57079633;

float ign(vec2 p) {
    return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
}

vec3 pos_rel_from_depth(vec2 uv, float depth) {
    vec4 clip = vec4(uv * 2.0 - 1.0, depth, 1.0);
    vec4 p = scene.inv_view_proj * clip;
    return p.xyz / p.w;
}

float integrate_arc(float h1, float h2, float n_ang) {
    float cos_n = cos(n_ang);
    float sin_n = sin(n_ang);
    float a1 = -cos(2.0 * h1 - n_ang) + cos_n + 2.0 * h1 * sin_n;
    float a2 = -cos(2.0 * h2 - n_ang) + cos_n + 2.0 * h2 * sin_n;
    return 0.25 * (a1 + a2);
}

void main() {
    float depth = texture(depth_tex, v_uv).r;
    if (depth >= 0.9999995) {
        out_ao_dist = vec4(1.0, 65000.0, 0.0, 1.0);
        return;
    }

    vec3 P = pos_rel_from_depth(v_uv, depth);
    float view_dist = length(P);

    // 150 m ötesinde temas gölgesini tamamen söndür (uzak dağ siluetlerinde koyu hale olmasın)
    if (view_dist > 150.0) {
        out_ao_dist = vec4(1.0, min(view_dist, 60000.0), 0.0, 1.0);
        return;
    }

    vec3 V = -P / max(view_dist, 1e-4);

    // Tam çözünürlük komşu derinliklerinden kenar-korumalı yüzey normali çıkarımı
    vec2 full_res = max(scene.screen_hud_params.xy, vec2(1.0));
    vec2 px = 1.0 / full_res;

    float d_l = texture(depth_tex, clamp(v_uv - vec2(px.x, 0.0), vec2(0.001), vec2(0.999))).r;
    float d_r = texture(depth_tex, clamp(v_uv + vec2(px.x, 0.0), vec2(0.001), vec2(0.999))).r;
    float d_u = texture(depth_tex, clamp(v_uv - vec2(0.0, px.y), vec2(0.001), vec2(0.999))).r;
    float d_d = texture(depth_tex, clamp(v_uv + vec2(0.0, px.y), vec2(0.001), vec2(0.999))).r;

    vec3 P_l = pos_rel_from_depth(v_uv - vec2(px.x, 0.0), d_l);
    vec3 P_r = pos_rel_from_depth(v_uv + vec2(px.x, 0.0), d_r);
    vec3 P_u = pos_rel_from_depth(v_uv - vec2(0.0, px.y), d_u);
    vec3 P_d = pos_rel_from_depth(v_uv + vec2(0.0, px.y), d_d);

    vec3 dx_l = P - P_l;
    vec3 dx_r = P_r - P;
    vec3 dPdx = (dot(dx_l, dx_l) < dot(dx_r, dx_r)) ? dx_l : dx_r;

    vec3 dy_u = P - P_u;
    vec3 dy_d = P_d - P;
    vec3 dPdy = (dot(dy_u, dy_u) < dot(dy_d, dy_d)) ? dy_u : dy_d;

    vec3 N = cross(dPdx, dPdy);
    float n_len = length(N);
    if (n_len < 1e-6) {
        out_ao_dist = vec4(1.0, min(view_dist, 60000.0), 0.0, 1.0);
        return;
    }
    N /= n_len;
    if (dot(N, V) < 0.0) {
        N = -N;
    }

    // Kamera FOV ölçeğini ve ekran eksenlerini doğrudan inv_view_proj'den çıkar (eğik yüzeyde bile %100 kararlı)
    vec4 pc0 = scene.inv_view_proj * vec4(0.0, 0.0, 0.5, 1.0);
    vec4 pc_r = scene.inv_view_proj * vec4(1.0, 0.0, 0.5, 1.0);
    vec4 pc_d = scene.inv_view_proj * vec4(0.0, 1.0, 0.5, 1.0);
    vec3 rd0 = normalize(pc0.xyz / pc0.w);
    vec3 rd_r = normalize(pc_r.xyz / pc_r.w);
    vec3 rd_d = normalize(pc_d.xyz / pc_d.w);
    float cos_hf = clamp(dot(rd0, rd_d), 0.1, 0.9999);
    float tan_hf = sqrt(max(1.0 - cos_hf * cos_hf, 1e-6)) / cos_hf;

    // Yakında 48 cm sıkı 6.25 cm voksel temas gölgesi, uzakta 2.1 m ağaç/kaya oyuğu gölgesi
    float world_radius = clamp(0.48 + view_dist * 0.026, 0.48, 2.10);
    float uv_rad_y = world_radius / max(2.0 * view_dist * tan_hf, 1e-4);
    float aspect = full_res.x / full_res.y;
    vec2 uv_rad = clamp(vec2(uv_rad_y / aspect, uv_rad_y), px * 3.0, vec2(0.068, 0.068));

    // Piksel başına IGN ile döndürülmüş 2 dilim × 2 yön × 3 adım = 12 derinlik örneği
    float noise_a = ign(gl_FragCoord.xy);
    float noise_s = ign(gl_FragCoord.xy + vec2(17.0, 31.0));

    // Ekran eksenlerinin 3B kamera-göreli karşılığı (projeksiyon düzlemi)
    vec3 raw_right = rd_r - rd0;
    vec3 raw_down = rd_d - rd0;
    vec3 screen_right = normalize(raw_right - V * dot(raw_right, V));
    vec3 screen_down  = normalize(raw_down  - V * dot(raw_down,  V));

    float visibility = 0.0;
    const int SLICES = 2;
    const int STEPS = 3;

    for (int s = 0; s < SLICES; ++s) {
        float phi = (float(s) + noise_a) * (PI / float(SLICES));
        vec2 dir_uv = vec2(cos(phi), sin(phi)) * uv_rad;
        vec3 slice_dir = normalize(screen_right * cos(phi) + screen_down * sin(phi));

        // Yüzey normalini dilim düzlemine (slice_dir, V) izdüşür
        vec3 ortho_n = cross(V, slice_dir);
        vec3 proj_n = N - ortho_n * dot(N, ortho_n);
        float proj_n_len = length(proj_n);
        if (proj_n_len < 1e-5) {
            visibility += 1.0;
            continue;
        }
        vec3 proj_n_unit = proj_n / proj_n_len;
        float cos_n_ang = clamp(dot(proj_n_unit, V), -1.0, 1.0);
        float n_sign = (dot(proj_n_unit, slice_dir) >= 0.0) ? 1.0 : -1.0;
        float n_ang = n_sign * acos(cos_n_ang);

        float max_c1 = -1.0;
        float max_c2 = -1.0;

        for (int side = 0; side < 2; ++side) {
            float sgn = (side == 0) ? 1.0 : -1.0;
            float max_c = -1.0;
            for (int st = 0; st < STEPS; ++st) {
                float t = (float(st) + 0.25 + 0.70 * noise_s) / float(STEPS);
                float r = t * t;
                vec2 suv = v_uv + dir_uv * (sgn * r);
                if (suv.x <= 0.001 || suv.x >= 0.999 || suv.y <= 0.001 || suv.y >= 0.999) {
                    continue;
                }
                float sd = texture(depth_tex, suv).r;
                if (sd >= 0.9999995) {
                    continue;
                }
                vec3 S = pos_rel_from_depth(suv, sd);
                vec3 D = S - P;
                float d2 = dot(D, D);
                if (d2 < 1e-6) {
                    continue;
                }
                float d_len = sqrt(d2);
                // Mesafe ve kalınlık sönümü: ince çimen ve dalların arkadaki yüzeye siyah hale atmasını engeller
                float norm_d = d_len / world_radius;
                if (norm_d >= 1.0) {
                    continue;
                }
                float falloff = 1.0 - norm_d * norm_d;
                float cos_h = dot(D / d_len, V);
                // Hafif eğim eşiği (6.25 cm voksel merdivenlerinde kendi-kendini gölgeleme gürültüsünü keser)
                float h_val = mix(-1.0, cos_h - 0.035, falloff);
                max_c = max(max_c, h_val);
            }
            if (side == 0) {
                max_c1 = max_c;
            } else {
                max_c2 = max_c;
            }
        }

        float h1 = acos(clamp(max_c1, -1.0, 1.0));
        float h2 = -acos(clamp(max_c2, -1.0, 1.0));
        h1 = n_ang + min(h1 - n_ang, HALF_PI);
        h2 = n_ang + max(h2 - n_ang, -HALF_PI);

        visibility += proj_n_len * integrate_arc(h1, h2, n_ang);
    }

    float ao = clamp(visibility / float(SLICES), 0.0, 1.0);
    // Belirgin temas gölgesi eğrisi + genişletilmiş mesafe sönümü (ağaç dipleri ve teras köşelerini netleştirir)
    ao = pow(ao, 1.42);
    float dist_fade = 1.0 - smoothstep(82.0, 148.0, view_dist);
    ao = mix(1.0, mix(0.30, 1.0, ao), dist_fade);

    out_ao_dist = vec4(ao, min(view_dist, 60000.0), 0.0, 1.0);
}
