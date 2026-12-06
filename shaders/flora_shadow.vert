#version 460

layout(location = 0) in vec4 in_pos_wind;
layout(location = 1) in vec4 in_norm_ao;
layout(location = 2) in vec4 in_color_tint;

layout(location = 3) in vec4 inst_pos_scale;
layout(location = 4) in vec4 inst_rot_color;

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

layout(push_constant) uniform FloraPush {
    vec4 anchor_fade;
    uvec4 cascade_pad; // x: shadow cascade index (0 or 1)
} pc;

float hash_inst(uint id) {
    uint h = id * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    h = (h >> 22u) ^ h;
    return float(h & 0xFFFFFFu) / 16777216.0;
}

void main() {
    vec3 base_rel = pc.anchor_fade.xyz + inst_pos_scale.xyz;
    float dist = length(base_rel);
    float max_d = (pc.anchor_fade.w > 1.0) ? pc.anchor_fade.w : 160.0;
    if (dist >= max_d) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }
    float density_falloff = 1.0 - smoothstep(50.0, max_d, dist);
    if (dist > 50.0 && hash_inst(uint(gl_InstanceIndex)) > density_falloff) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }

    float yaw = inst_rot_color.x;
    float cy = cos(yaw);
    float sy = sin(yaw);
    float inst_rnd = hash_inst(uint(gl_InstanceIndex) ^ 0x9E37u);
    float eff_scale = inst_pos_scale.w;

    vec3 local = in_pos_wind.xyz * eff_scale;
    vec3 rot_p = vec3(local.x * cy - local.z * sy, local.y, local.x * sy + local.z * cy);

    vec3 world_base = scene.cam_pos_time.xyz + base_rel;
    float time = scene.cam_pos_time.w;
    if (in_norm_ao.w < 0.0) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    } else {
        float bend_w = pow(clamp(in_pos_wind.w, 0.0, 1.0), 1.5);
        if (world_base.y < 63.6) {
            float cur_x = sin(world_base.x * 0.28 + world_base.z * 0.19 + time * 1.15 + inst_rnd * 6.28318);
            float cur_z = cos(world_base.x * 0.21 - world_base.z * 0.31 + time * 0.92 + inst_rnd * 4.71239);
            float sw = bend_w * eff_scale * 0.14;
            rot_p.x += cur_x * sw;
            rot_p.z += cur_z * sw;
        } else {
            vec2 wind_v = scene.wind_params.xy;
            float wind_spd = length(wind_v);
            vec2 wind_dir = (wind_spd > 0.05) ? (wind_v / wind_spd) : vec2(0.92, 0.39);
            float wind_scale = clamp(0.65 + wind_spd * 0.24, 0.65, 2.60);
            float w_proj = dot(world_base.xz, wind_dir);
            float w_perp = dot(world_base.xz, vec2(-wind_dir.y, wind_dir.x));
            float gust = sin(w_proj * 0.14 + w_perp * 0.06 - time * (1.5 + wind_spd * 0.22)) * 0.65
                       + cos(w_proj * 0.29 - w_perp * 0.17 - time * (2.6 + wind_spd * 0.28)) * 0.35;
            float flutter = sin(world_base.x * 1.85 + world_base.z * 2.15 + time * (5.6 + wind_spd * 0.45) + inst_rnd * 6.28318) * 0.26;
            float w_amp = bend_w * eff_scale * 0.15 * wind_scale;
            float lean = clamp(wind_spd * 0.055, 0.0, 0.35) * bend_w * eff_scale;
            rot_p.x += wind_dir.x * (lean + gust * w_amp) + flutter * w_amp;
            rot_p.z += wind_dir.y * (lean + gust * w_amp) - flutter * 0.6 * w_amp;
        }
    }

    uint ci = pc.cascade_pad.x;
    gl_Position = scene.light_vp[ci] * vec4(base_rel + rot_p, 1.0);
}
