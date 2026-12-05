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

layout(location = 0) out vec4 out_color;

void main() {
    if (v_alpha <= 0.002) {
        discard;
    }

    float day_t = smoothstep(-0.08, 0.22, scene.sun_dir_intensity.y);
    float lightning = scene.wind_params.w;

    if (v_kind == 0u) {
        // Yağmur çizgisi: yatayda yumuşak, dikeyde uçlara doğru sönümlenen ince damla
        float edge_x = 1.0 - abs(v_uv.x * 2.0 - 1.0);
        float edge_y = sin(v_uv.y * 3.14159265);
        float a = pow(edge_x, 1.6) * edge_y * v_alpha * 0.42;
        if (a <= 0.004) {
            discard;
        }
        vec3 col = mix(vec3(0.18, 0.24, 0.34), vec3(0.68, 0.78, 0.88), day_t);
        col += vec3(0.45, 0.62, 0.95) * lightning * 0.8;
        out_color = vec4(col, a);
    } else {
        // Kar tanesi: yumuşak dairesel/kristal profil
        vec2 d = v_uv * 2.0 - 1.0;
        float r2 = dot(d, d);
        if (r2 > 1.0) {
            discard;
        }
        float soft = pow(1.0 - r2, 1.8);
        float a = soft * v_alpha * 0.82;
        vec3 col = mix(vec3(0.28, 0.34, 0.48), vec3(0.95, 0.97, 1.00), day_t);
        out_color = vec4(col, a);
    }
}
