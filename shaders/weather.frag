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
    vec4 weather_params;
    vec4 wind_params;
} scene;

layout(location = 0) in vec2 v_uv;
layout(location = 1) in float v_alpha;
layout(location = 2) flat in uint v_kind;
layout(location = 3) in vec4 v_tint;

layout(location = 0) out vec4 out_color;

void main() {
    if (v_alpha <= 0.002) {
        discard;
    }

    float day_t = smoothstep(-0.08, 0.22, scene.sun_dir_intensity.y);
    float sunset_t = smoothstep(-0.14, 0.08, scene.sun_dir_intensity.y) * (1.0 - smoothstep(0.14, 0.42, scene.sun_dir_intensity.y));
    float lightning = scene.wind_params.w;

    if (v_kind == 0u) {
        // İnce, zarif, yarı-saydam yağmur damlası çizgisi (kaba beyaz çubuk yerine doğal su izi!)
        float edge_x = 1.0 - abs(v_uv.x * 2.0 - 1.0);
        float edge_y = sin(v_uv.y * 3.14159265);
        float layer_mul = v_tint.x;
        float a = pow(edge_x, 2.2) * pow(edge_y, 1.35) * v_alpha * (0.24 * layer_mul);
        if (a <= 0.004) {
            discard;
        }
        vec3 col = mix(vec3(0.03, 0.05, 0.09), vec3(0.46, 0.58, 0.70), day_t);
        col = mix(col, vec3(0.68, 0.56, 0.48), sunset_t * 0.40);
        col += vec3(0.55, 0.72, 1.0) * lightning * 0.85;
        out_color = vec4(col, a);
    } else if (v_kind == 1u) {
        // Hafif 6-köşeli kristal dokulu, yumuşak haleli kar tanesi
        vec2 d = v_uv * 2.0 - 1.0;
        float r2 = dot(d, d);
        if (r2 > 1.0) {
            discard;
        }
        float r = sqrt(r2);
        float ang = atan(d.y, d.x) + v_tint.w;
        float crystal = 0.78 + 0.22 * cos(6.0 * ang);
        float soft = pow(clamp(1.0 - r / crystal, 0.0, 1.0), 1.55);
        float core = exp(-r2 * 6.0) * 0.35;
        float a = clamp(soft + core, 0.0, 1.0) * v_alpha * (0.76 * v_tint.x);
        vec3 col = mix(vec3(0.07, 0.10, 0.18), vec3(0.86, 0.92, 0.99), day_t);
        col = mix(col, vec3(0.95, 0.78, 0.68), sunset_t * 0.30);
        col += vec3(0.45, 0.62, 0.95) * lightning * 0.45;
        out_color = vec4(col, a);
    } else if (v_kind == 2u) {
        // Polen / toz / buz zerresi (yumuşak ışık zerresi, HDR bloom eşiğini aşmaz)
        vec2 d = v_uv * 2.0 - 1.0;
        float r2 = dot(d, d);
        if (r2 > 1.0) {
            discard;
        }
        float soft = pow(1.0 - r2, 2.2);
        float a = soft * v_alpha * 0.56;
        vec3 sun_warm = mix(vec3(0.04, 0.06, 0.12), mix(vec3(1.0, 0.94, 0.78), vec3(1.10, 0.64, 0.36), sunset_t), day_t);
        vec3 col = v_tint.rgb * sun_warm * (0.75 + 0.35 * v_tint.a);
        out_color = vec4(min(col, vec3(0.75)), a);
    } else {
        // Rüzgarda süzülen düşen yaprak (eliptik yaprak silüeti, HDR uyumlu)
        vec2 d = v_uv * 2.0 - 1.0;
        float shape = d.x * d.x + pow(abs(d.y) + abs(d.x) * 0.25, 2.0);
        if (shape > 0.92) {
            discard;
        }
        float edge = smoothstep(0.92, 0.55, shape);
        float vein = 0.88 + 0.12 * smoothstep(0.18, 0.0, abs(d.y));
        float a = edge * v_alpha * 0.68;
        vec3 light_mul = mix(vec3(0.04, 0.06, 0.11), mix(vec3(0.95, 0.90, 0.78), vec3(1.05, 0.65, 0.38), sunset_t), day_t);
        vec3 col = v_tint.rgb * light_mul * vein;
        out_color = vec4(min(col, vec3(0.65)), a);
    }
}
