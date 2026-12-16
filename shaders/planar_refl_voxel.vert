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
    vec4 shadow_params;
    vec4 planet_seed_params;
    vec4 brush_sphere;
    vec4 weather_params;
    vec4 wind_params;
} scene;

struct GpuChunkMeta {
    vec4 origin_scale;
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

layout(location = 0) out vec3 v_world_pos;
layout(location = 1) out vec3 v_rel_pos;
layout(location = 2) out vec3 v_normal;
layout(location = 3) out vec3 v_color;
layout(location = 4) out float v_ao;

const vec3 NORMALS[6] = vec3[6](
    vec3( 1.0,  0.0,  0.0),
    vec3(-1.0,  0.0,  0.0),
    vec3( 0.0,  1.0,  0.0),
    vec3( 0.0, -1.0,  0.0),
    vec3( 0.0,  0.0,  1.0),
    vec3( 0.0,  0.0, -1.0)
);

void main() {
    GpuChunkMeta meta = chunk_metas[gl_InstanceIndex];
    vec4 origin_scale = meta.origin_scale;
    bool is_smooth = (in_packed0 & 0x80000000u) != 0u;
    vec3 rel_pos;
    vec3 normal;
    float ao;

    if (is_smooth) {
        float lx = float(in_packed0 & 0x3Fu);
        float lz = float((in_packed0 >> 6u) & 0x3Fu);
        float y_step = clamp(origin_scale.w * 0.0625, 0.03125, 1.0);
        float rel_y = origin_scale.y + float((in_packed0 >> 12u) & 0x7FFu) * y_step;
        float sx = (float((in_packed0 >> 23u) & 0xFu) / 7.5) - 1.0;
        float sz = (float((in_packed0 >> 27u) & 0xFu) / 7.5) - 1.0;
        float nx = sx * abs(sx);
        float nz = sz * abs(sz);
        float ny = sqrt(max(1.0 - nx * nx - nz * nz, 0.02));
        rel_pos = vec3(
            origin_scale.x + lx * origin_scale.w,
            rel_y,
            origin_scale.z + lz * origin_scale.w
        );
        normal = normalize(vec3(nx, ny, nz));
        ao = mix(0.84, 1.0, clamp(ny, 0.0, 1.0));
    } else {
        float lx = float(in_packed0 & 0x3Fu);
        float ly = float((in_packed0 >> 6u) & 0x3Fu);
        float lz = float((in_packed0 >> 12u) & 0x3Fu);
        uint face_n_id = min((in_packed0 >> 18u) & 0x7u, 5u);
        uint ao_q = (in_packed0 >> 21u) & 0x3u;
        rel_pos = origin_scale.xyz + vec3(lx, ly, lz) * origin_scale.w;
        normal = NORMALS[face_n_id];
        ao = 0.42 + (float(ao_q) / 3.0) * 0.58;
        if ((meta.flags.z & 1u) != 0u) {
            vec3 local_v = vec3(lx, ly, lz) * origin_scale.w;
            vec3 pv = meta.pivot_local.xyz;
            rel_pos = origin_scale.xyz + pv + quat_rotate(meta.rot_quat, local_v - pv);
            normal = normalize(quat_rotate(meta.rot_quat, normal));
        }
    }

    vec3 color = vec3(
        float(in_color_rgba & 0xFFu),
        float((in_color_rgba >> 8u) & 0xFFu),
        float((in_color_rgba >> 16u) & 0xFFu)
    ) / 255.0;

    v_rel_pos = rel_pos;
    v_world_pos = rel_pos + scene.cam_pos_time.xyz;
    v_normal = normal;
    v_color = color;
    v_ao = ao;

    // Su yüzeyi (Y = 64.0 m) düzlemine göre RTE dikey ayna yansıması
    float water_rel_y = 64.0 - scene.cam_pos_time.y;
    vec3 mirrored_rel = vec3(rel_pos.x, 2.0 * water_rel_y - rel_pos.y, rel_pos.z);
    gl_Position = scene.view_proj * vec4(mirrored_rel, 1.0);
}
