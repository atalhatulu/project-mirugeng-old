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
        float gust = sin(world_base.x * 0.12 + world_base.z * 0.08 + time * 1.8) * 0.65
                   + cos(world_base.x * 0.27 - world_base.z * 0.19 + time * 2.9) * 0.35;
        float flutter = sin(world_base.x * 1.85 + world_base.z * 2.15 + time * 6.8 + inst_rnd * 6.28) * 0.28;
        float bend_w = pow(clamp(in_pos_wind.w, 0.0, 1.0), 1.5);
        float w_amp = bend_w * eff_scale * 0.16;
        rot_p.x += (gust + flutter) * w_amp;
        rot_p.z += (gust * 0.55 - flutter * 0.45) * w_amp;
    }

    uint ci = pc.cascade_pad.x;
    gl_Position = scene.light_vp[ci] * vec4(base_rel + rot_p, 1.0);
}
