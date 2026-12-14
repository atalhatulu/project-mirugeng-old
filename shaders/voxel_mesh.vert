#version 460

layout(location = 0) in uint in_packed0;
layout(location = 1) in uint in_color_rgba;

layout(std140, set = 0, binding = 0) uniform SceneUBO {
    mat4 view_proj;
    mat4 inv_view_proj;
    mat4 light_vp[2];
    vec4 cam_pos_time;      // xyz: cam pos (m), w: elapsed time (s)
    vec4 sun_dir_intensity; // xyz: unit sun dir, w: sun intensity
    vec4 fog_color_density; // xyz: horizon fog rgb, w: fog density
    vec4 screen_hud_params; // x: width, y: height, z: hud_enabled (1/0), w: wireframe (1/0)
    vec4 shadow_params;     // x: c0_dist, y: c1_dist, z: shadow_enabled (1/0), w: 1.0/shadow_res
    vec4 planet_seed_params; // z: debug_lod_colors (1/0)
    vec4 brush_sphere;
    vec4 weather_params;
    vec4 wind_params;
} scene;

struct GpuChunkMeta {
    vec4 origin_scale; // xyz: kamera-merkezli (RTE) chunk başlangıcı (m), w: voxel_m
    uvec4 flags;       // x: fade_u32, y: active_load_flash (0..65535)
    vec4 aabb_min;
    vec4 aabb_max;
};

layout(std430, set = 0, binding = 5) readonly buffer ChunkMetaBuf {
    GpuChunkMeta chunk_metas[];
};

layout(location = 0) out vec3 v_rel_pos;
layout(location = 1) out vec3 v_normal;
layout(location = 2) out vec3 v_color;
layout(location = 3) out float v_ao;
layout(location = 4) flat out uint v_flags;
layout(location = 5) flat out float v_voxel_m;
layout(location = 6) flat out uint v_fade_raw;
layout(location = 7) flat out float v_flash;
layout(location = 8) out vec3 v_tex_pos;
layout(location = 9) flat out uint v_chunk_hash;

const vec3 NORMALS[6] = vec3[6](
    vec3( 1.0,  0.0,  0.0),
    vec3(-1.0,  0.0,  0.0),
    vec3( 0.0,  1.0,  0.0),
    vec3( 0.0, -1.0,  0.0),
    vec3( 0.0,  0.0,  1.0),
    vec3( 0.0,  0.0, -1.0)
);

const uint SMOOTH_MAT_LUT[16] = uint[16](
    3u, 1u, 2u, 4u, 5u, 9u, 10u, 22u,
    25u, 26u, 27u, 28u, 29u, 18u, 32u, 16u
);

void main() {
    GpuChunkMeta meta = chunk_metas[gl_InstanceIndex];
    vec4 origin_scale = meta.origin_scale;
    bool is_smooth = (in_packed0 & 0x80000000u) != 0u;
    vec3 rel_pos;
    vec3 normal;
    float ao;
    uint face_n_id = 2u;

    if (is_smooth) {
        float lx = float(in_packed0 & 0x3Fu);
        float lz = float((in_packed0 >> 6u) & 0x3Fu);
        float y_step = clamp(origin_scale.w * 0.0625, 0.03125, 1.0);
        float rel_y = origin_scale.y + float((in_packed0 >> 12u) & 0x7FFu) * y_step;
        // 4+4-bit kuadratik normal çözümü (yamaçlarda 1°-4° hassasiyet -> 0 kamuflaj bandı!)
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
        vec3 an = abs(normal);
        if (an.y >= an.x && an.y >= an.z) {
            face_n_id = (normal.y >= 0.0) ? 2u : 3u;
        } else if (an.x >= an.z) {
            face_n_id = (normal.x >= 0.0) ? 0u : 1u;
        } else {
            face_n_id = (normal.z >= 0.0) ? 4u : 5u;
        }
    } else {
        float lx = float(in_packed0 & 0x3Fu);
        float ly = float((in_packed0 >> 6u) & 0x3Fu);
        float lz = float((in_packed0 >> 12u) & 0x3Fu);
        uint n_id = (in_packed0 >> 18u) & 0x7u;
        uint ao_i = (in_packed0 >> 21u) & 0x3u;
        face_n_id = min(n_id, 5u);
        rel_pos = origin_scale.xyz + vec3(lx, ly, lz) * origin_scale.w;
        normal = NORMALS[face_n_id];
        ao = 0.48 + float(ao_i) * 0.173;
    }

    uint flags_low = (in_color_rgba >> 24u) & 0x0Fu;
    if ((flags_low & 1u) != 0u && normal.y > 0.5) {
        float cam_dist = length(rel_pos);
        float detail_near = exp(-cam_dist * 0.0075) * (1.0 - smoothstep(140.0, 260.0, cam_dist));
        float shore_damp = smoothstep(0.68, 0.98, ao);
        float lod_damp = 1.0 - smoothstep(1.0, 4.0, origin_scale.w);
        if (detail_near > 0.002 && shore_damp > 0.002 && lod_damp > 0.002) {
            vec2 wp = rel_pos.xz + scene.cam_pos_time.xz;
            float world_y = rel_pos.y + scene.cam_pos_time.y;
            float river_damp = mix(1.0, 0.45, smoothstep(64.5, 66.0, world_y));
            float t = scene.cam_pos_time.w;
            vec2 wind_v = scene.wind_params.xy;
            float wind_spd = length(wind_v);
            vec2 wind_dir = (wind_spd > 0.05) ? (wind_v / wind_spd) : vec2(0.92, 0.39);
            vec2 wind_perp = vec2(-wind_dir.y, wind_dir.x);
            float wave_amp = clamp(0.055 + wind_spd * 0.016, 0.045, 0.20);
            vec2 w_drift = wind_dir * (t * (0.65 + wind_spd * 0.28));
            float wu = dot(wp - w_drift, wind_dir);
            float wv = dot(wp - w_drift, wind_perp);
            float w1 = sin(wu * 0.38 + wv * 0.12 + t * 1.35);
            float w2 = cos(wv * 0.58 - wu * 0.20 - t * 1.10) * 0.52;
            float w3 = sin((wu + wv) * 0.88 + t * 1.95) * 0.26;
            float w4 = cos((wu * 0.72 - wv * 1.05) - t * 1.65) * 0.16;
            float wave_disp = (w1 + w2 + w3 + w4) * (wave_amp * 0.48) * shore_damp * detail_near * lod_damp * river_damp;
            rel_pos.y += wave_disp;
        }
    }

    v_rel_pos = rel_pos;

    // Dinamik küre gezegen eğriliği (`planet_seed_params.x = R`, 2 km .. 1,737.4 km) — RTE iptal-hatasız formül:
    // rel_y * cos(theta) - 2*(R + cam_y)*sin^2(theta/2) -> yüzlerce km uzakta bile 0 kayan nokta titremesi!
    float PLANET_R = max(scene.planet_seed_params.x, 1000.0);
    vec2 rel_xz = rel_pos.xz;
    float d = length(rel_xz);
    vec3 curved_rel_pos = rel_pos;
    if (d > 0.001) {
        float theta = d / PLANET_R;
        float sin_t = sin(theta);
        float cos_t = cos(theta);
        float sin_half = sin(0.5 * theta);
        float world_y = rel_pos.y + scene.cam_pos_time.y;
        float h_scale = ((PLANET_R + world_y) * sin_t) / d;
        float curved_rel_y = rel_pos.y * cos_t - 2.0 * (PLANET_R + scene.cam_pos_time.y) * sin_half * sin_half;
        curved_rel_pos = vec3(
            rel_xz.x * h_scale,
            curved_rel_y,
            rel_xz.y * h_scale
        );
        // Normali küre eğriliğine göre hafifçe döndür
        vec2 dir_xz = rel_xz / d;
        float n_rad = dot(normal.xz, dir_xz);
        vec3 n_tan = vec3(normal.x - dir_xz.x * n_rad, 0.0, normal.z - dir_xz.y * n_rad);
        float new_n_rad = n_rad * cos_t + normal.y * sin_t;
        float new_n_y = normal.y * cos_t - n_rad * sin_t;
        normal = normalize(n_tan + vec3(dir_xz.x * new_n_rad, new_n_y, dir_xz.y * new_n_rad));
    }
    v_normal = normal;

    float r = float(in_color_rgba & 0xFFu) / 255.0;
    float g = float((in_color_rgba >> 8u) & 0xFFu) / 255.0;
    float b = float((in_color_rgba >> 16u) & 0xFFu) / 255.0;
    v_color = vec3(r, g, b);
    uint mat_id = is_smooth
        ? SMOOTH_MAT_LUT[(in_color_rgba >> 28u) & 0xFu]
        : ((in_packed0 >> 23u) & 0xFFu);
    v_flags = ((in_color_rgba >> 24u) & 0x0Fu) | ((mat_id & 0xFFu) << 8u) | ((face_n_id & 7u) << 16u);

    v_ao = ao;
    v_voxel_m = origin_scale.w;
    v_fade_raw = meta.flags.x;
    v_flash = float(meta.flags.y) / 65535.0;
    v_chunk_hash = meta.flags.w;
    if (is_smooth) {
        float lx = float(in_packed0 & 0x3Fu);
        float lz = float((in_packed0 >> 6u) & 0x3Fu);
        float ly = float((in_packed0 >> 12u) & 0x7FFu) * 0.0625;
        v_tex_pos = vec3(lx, ly, lz);
    } else {
        float lx = float(in_packed0 & 0x3Fu);
        float ly = float((in_packed0 >> 6u) & 0x3Fu);
        float lz = float((in_packed0 >> 12u) & 0x3Fu);
        v_tex_pos = vec3(lx, ly, lz);
    }

    gl_Position = scene.view_proj * vec4(curved_rel_pos, 1.0);
}
