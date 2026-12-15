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
        // Keskin dikey mikro-voksel yağmur bloğu (1x5 prizma, üst-sol ışık pahı + hafif saydamlık)
        float bevel = mix(0.76, 1.12, smoothstep(0.0, 1.0, (1.0 - v_uv.x) * 0.55 + v_uv.y * 0.45));
        float border = step(0.10, min(min(v_uv.x, 1.0 - v_uv.x), min(v_uv.y, 1.0 - v_uv.y)));
        float a = v_alpha * (0.48 * v_tint.x);
        if (a <= 0.004) {
            discard;
        }
        vec3 col = mix(vec3(0.05, 0.08, 0.14), vec3(0.56, 0.68, 0.80), day_t) * bevel * mix(0.86, 1.0, border);
        col = mix(col, vec3(0.72, 0.62, 0.56), sunset_t * 0.32);
        col += vec3(0.55, 0.72, 1.0) * lightning * 0.85;
        out_color = vec4(col, a);
    } else if (v_kind == 1u) {
        // Keskin 3B gölgeli mikro-voksel kar küpü (yuvarlak bulanıklık yok, 6.25 cm sanat dili!)
        float shade = mix(0.78, 1.06, (1.0 - v_uv.x) * 0.45 + v_uv.y * 0.55);
        float edge = step(0.12, min(min(v_uv.x, 1.0 - v_uv.x), min(v_uv.y, 1.0 - v_uv.y)));
        float a = v_alpha * (0.88 * v_tint.x);
        vec3 col = mix(vec3(0.10, 0.14, 0.22), vec3(0.90, 0.95, 1.00), day_t) * shade * mix(0.88, 1.0, edge);
        col = mix(col, vec3(0.96, 0.82, 0.74), sunset_t * 0.25);
        col += vec3(0.45, 0.62, 0.95) * lightning * 0.45;
        out_color = vec4(col, a);
    } else if (v_kind == 2u) {
        // Keskin mikro-voksel kırağı / savrulan kar tozu küpü (3B yüz tonlamalı kare blok)
        float shade = mix(0.76, 1.08, (1.0 - v_uv.x) * 0.45 + v_uv.y * 0.55);
        float a = v_alpha * 0.72;
        vec3 sun_cool = mix(vec3(0.08, 0.12, 0.20), mix(vec3(0.92, 0.97, 1.04), vec3(1.04, 0.74, 0.54), sunset_t), day_t);
        vec3 col = v_tint.rgb * sun_cool * shade * (0.82 + 0.28 * v_tint.a);
        out_color = vec4(min(col, vec3(0.85)), a);
    } else {
        // Rüzgarla savrulan keskin mikro-voksel dal / ladin iğne parçası (dikdörtgen 3B blok)
        float shade = mix(0.70, 1.12, (1.0 - v_uv.x) * 0.40 + v_uv.y * 0.60);
        float edge = step(0.10, min(min(v_uv.x, 1.0 - v_uv.x), min(v_uv.y, 1.0 - v_uv.y)));
        float a = v_alpha * 0.90;
        vec3 light_mul = mix(vec3(0.06, 0.09, 0.15), mix(vec3(0.92, 0.96, 1.02), vec3(1.02, 0.72, 0.50), sunset_t), day_t);
        vec3 col = v_tint.rgb * light_mul * shade * mix(0.82, 1.0, edge);
        out_color = vec4(min(col, vec3(0.75)), a);
    }
}
