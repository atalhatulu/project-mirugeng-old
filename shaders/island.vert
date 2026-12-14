#version 460

layout(location = 0) in uvec4 in_pos;       // chunk-yerel 0..=32
layout(location = 1) in uint in_packed;      // byte0=normal_idx, byte1=ao, byte2=mat_id, byte3=flags
layout(location = 2) in vec4 in_color;       // R8G8B8A8_UNORM

layout(set = 0, binding = 0) uniform SceneUBO {
    mat4 view_proj;
    mat4 inv_view_proj;
    vec4 cam_pos_time;     // xyz: cam_pos, w: time
    vec4 sun_dir_hud;      // xyz: sun_dir, w: hud_enabled (1/0)
    vec4 screen_params;    // xy: width, height
} scene;

layout(push_constant) uniform ChunkPC {
    vec4 rel_origin_scale; // xyz: chunk_origin - cam_pos, w: voxel_m
    vec4 world_origin_pad; // xyz: chunk_origin, w: 0
} pc;

layout(location = 0) out vec3 v_rel_pos;
layout(location = 1) out vec3 v_world_pos;
layout(location = 2) out vec3 v_tex_pos;
layout(location = 3) out vec3 v_color;
layout(location = 4) out float v_ao;
layout(location = 5) flat out uint v_normal_idx;
layout(location = 6) flat out uint v_mat_flags;
layout(location = 7) flat out float v_voxel_m;

void main() {
    vec3 local_vox = vec3(in_pos.xyz);
    float vox_m = pc.rel_origin_scale.w;
    vec3 rel_pos = pc.rel_origin_scale.xyz + local_vox * vox_m;
    vec3 world_pos = pc.world_origin_pad.xyz + local_vox * vox_m;

    gl_Position = scene.view_proj * vec4(rel_pos, 1.0);
    v_rel_pos = rel_pos;
    v_world_pos = world_pos;
    v_tex_pos = local_vox;
    v_color = in_color.rgb;
    v_ao = float((in_packed >> 8u) & 0xFFu) / 255.0;
    v_normal_idx = in_packed & 7u;
    v_mat_flags = (in_packed >> 16u) & 0xFFFFu; // low byte: mat_id, high byte: flags
    v_voxel_m = vox_m;
}
