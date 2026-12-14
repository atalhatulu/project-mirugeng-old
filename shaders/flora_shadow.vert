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
    if (inst_pos_scale.w < -10.0) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }
    vec3 base_rel = pc.anchor_fade.xyz + inst_pos_scale.xyz;
    float dist = length(base_rel);
    float max_d = (pc.anchor_fade.w > 1.0) ? pc.anchor_fade.w : 160.0;
    if (dist >= max_d) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }
    if (pc.cascade_pad.y == 0u) {
        float fade_start = min(50.0, max_d * 0.75);
        float density_falloff = 1.0 - smoothstep(fade_start, max_d, dist);
        if (dist > fade_start && hash_inst(uint(gl_InstanceIndex)) > density_falloff) {
            gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
            return;
        }
    }

    float yaw = inst_rot_color.x;
    float cy = cos(yaw);
    float sy = sin(yaw);
    float inst_rnd = hash_inst(uint(gl_InstanceIndex) ^ 0x9E37u);
    float eff_scale = abs(inst_pos_scale.w);

    vec3 local = in_pos_wind.xyz * eff_scale;
    vec3 rot_p;
    uint rpack = floatBitsToUint(inst_rot_color.x);
    if ((rpack & 0xF0000000u) == 0x50000000u) {
        const float PI_VAL = 3.14159265;
        float t_yaw  = (float(rpack & 1023u) / 1023.0 * 2.0 - 1.0) * PI_VAL;
        float t_tilt = (float((rpack >> 10u) & 1023u) / 1023.0) * PI_VAL;
        float t_roll = (float((rpack >> 20u) & 255u) / 255.0 * 2.0 - 1.0) * PI_VAL;
        float cr = cos(t_roll);
        float sr = sin(t_roll);
        vec3 p1 = vec3(local.x * cr - local.z * sr, local.y, local.x * sr + local.z * cr);
        float ct = cos(t_tilt);
        float st = sin(t_tilt);
        vec3 p2 = vec3(p1.x, p1.y * ct - p1.z * st, p1.y * st + p1.z * ct);
        float tyc = cos(t_yaw);
        float tys = sin(t_yaw);
        rot_p = vec3(p2.x * tyc + p2.z * tys, p2.y, -p2.x * tys + p2.z * tyc);
    } else {
        rot_p = vec3(local.x * cy - local.z * sy, local.y, local.x * sy + local.z * cy);
    }

    if (in_norm_ao.w < 0.0) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }

    uint ci = pc.cascade_pad.x;
    gl_Position = scene.light_vp[ci] * vec4(base_rel + rot_p, 1.0);
}
