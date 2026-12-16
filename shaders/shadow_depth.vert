#version 460

layout(location = 0) in uint in_packed0;
layout(location = 1) in uint in_color_rgba;

layout(std140, set = 0, binding = 0) uniform SceneUBO {
    mat4 view_proj;
    mat4 inv_view_proj;
    mat4 light_vp[2];
    vec4 cam_pos_time;
    vec4 sun_dir_intensity;
    vec4 fog_color_density;
    vec4 screen_hud_params;
    vec4 shadow_params; // x: c0_dist, y: c1_dist, z: shadow_enabled (1/0), w: 1.0/shadow_res
} scene;

struct GpuChunkMeta {
    vec4 origin_scale; // xyz: kamera-merkezli (RTE) chunk başlangıcı (m), w: voxel_m
    uvec4 flags;
    vec4 aabb_min;
    vec4 aabb_max;
    vec4 rot_quat;
    vec4 pivot_local;
};

vec3 quat_rotate(vec4 q, vec3 v) {
    vec3 t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

layout(std430, set = 0, binding = 5) readonly buffer ChunkMetaBuf {
    GpuChunkMeta chunk_metas[];
};

layout(push_constant) uniform ShadowPush {
    vec4 origin_scale;
    uvec4 cascade_pad; // x: cascade index (0 or 1)
} pc;

void main() {
    GpuChunkMeta meta = chunk_metas[gl_InstanceIndex];
    vec4 origin_scale = meta.origin_scale;
    vec3 world_pos;
    if ((in_packed0 & 0x80000000u) != 0u) {
        float lx = float(in_packed0 & 0x3Fu);
        float lz = float((in_packed0 >> 6u) & 0x3Fu);
        float y_step = clamp(origin_scale.w * 0.0625, 0.03125, 1.0);
        float world_y = origin_scale.y + float((in_packed0 >> 12u) & 0x7FFu) * y_step;
        world_pos = vec3(
            origin_scale.x + lx * origin_scale.w,
            world_y,
            origin_scale.z + lz * origin_scale.w
        );
    } else {
        float lx = float(in_packed0 & 0x3Fu);
        float ly = float((in_packed0 >> 6u) & 0x3Fu);
        float lz = float((in_packed0 >> 12u) & 0x3Fu);
        vec3 local_v = vec3(lx, ly, lz) * origin_scale.w;
        if ((meta.flags.z & 1u) != 0u) {
            vec3 pv = meta.pivot_local.xyz;
            world_pos = origin_scale.xyz + pv + quat_rotate(meta.rot_quat, local_v - pv);
        } else {
            world_pos = origin_scale.xyz + local_v;
        }
    }
    uint ci = min(pc.cascade_pad.x, 1u);
    gl_Position = scene.light_vp[ci] * vec4(world_pos, 1.0);
}
