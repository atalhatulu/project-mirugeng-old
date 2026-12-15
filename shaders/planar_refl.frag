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
} scene;

layout(location = 0) out vec4 out_color;

void main() {
    // Su seviyesi (Y = 64.0 m) altındaki su altı tabanı yansımaya girmez
    if (v_world_pos.y < 63.82) {
        discard;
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

    vec3 albedo = pow(clamp(v_color, 0.0, 1.0), vec3(2.15));
    float luma = dot(albedo, vec3(0.2126, 0.7152, 0.0722));
    vec3 night_albedo = mix(albedo, vec3(luma) * vec3(0.74, 0.86, 1.15), 0.62);
    vec3 eff_albedo = mix(night_albedo, albedo, day_t);

    float ao_lin = clamp(v_ao, 0.35, 1.0);
    vec3 lit = eff_albedo * (ambient * ao_lin + light_col * active_int * ndotl * mix(0.55, 0.95, ao_lin));

    // Ana sahneyle uyumlu mesafe sisi
    float dist = length(v_rel_pos);
    float fog_d = scene.fog_color_density.w;
    if (fog_d > 0.00001) {
        float fog_t = clamp(1.0 - exp(-dist * fog_d * 0.85), 0.0, 0.92);
        vec3 fog_lin = pow(max(scene.fog_color_density.rgb, vec3(0.0)), vec3(2.15));
        lit = mix(lit, fog_lin, fog_t);
    }

    out_color = vec4(lit, 1.0);
}
