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
    vec4 point_light_meta;
    vec4 point_lights_pos_rad[32];
    vec4 point_lights_col_int[32];
    vec4 point_lights_occ_a[32];
    vec4 point_lights_occ_b[32];
    vec4 cloud_params;
    vec4 gi_origin_cell;
    vec4 mirror_plane;
    vec4 rt_origin_cell;
    vec4 foliage_params;       // x: yumusak bitki modu (0=keskin A, 1=yumusak B), y: wrap diffuse, z: thin-foliage SSS, w: desaturasyon
} scene;

layout(push_constant) uniform FloraPush {
    vec4 anchor_fade;
    uvec4 cascade_pad;
} pc;

layout(location = 0) out vec3 v_world_pos;
layout(location = 1) out vec3 v_rel_pos;
layout(location = 2) out vec3 v_normal;
layout(location = 3) out vec3 v_color;
layout(location = 4) out float v_ao;

void main() {
    float scale = inst_pos_scale.w;
    if (scale <= 0.0) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        v_world_pos = vec3(0.0);
        v_rel_pos = vec3(0.0);
        v_normal = vec3(0.0, 1.0, 0.0);
        v_color = vec3(0.0);
        v_ao = 1.0;
        return;
    }

    float yaw = inst_rot_color.x;
    float cy = cos(yaw);
    float sy = sin(yaw);
    vec3 lp = in_pos_wind.xyz * scale;
    vec3 rot_p = vec3(lp.x * cy - lp.z * sy, lp.y, lp.x * sy + lp.z * cy);
    vec3 n = in_norm_ao.xyz;
    vec3 rot_n = normalize(vec3(n.x * cy - n.z * sy, n.y, n.x * sy + n.z * cy));

    vec3 rel_pos = pc.anchor_fade.xyz + inst_pos_scale.xyz + rot_p;
    vec3 world_pos = rel_pos + scene.cam_pos_time.xyz;

    v_world_pos = world_pos;
    v_rel_pos = rel_pos;
    v_normal = rot_n;
    v_color = mix(in_color_tint.rgb, in_color_tint.rgb * inst_rot_color.yzw, in_color_tint.a);
    v_ao = in_norm_ao.w;

    // Genel 3B ayna düzlemi (mirror_plane.xyz != 0) veya varsayılan su yüzeyi (Y = 64.0 m)
    vec3 mp_n = scene.mirror_plane.xyz;
    float mp_d = scene.mirror_plane.w;
    if (dot(mp_n, mp_n) < 0.25) {
        mp_n = vec3(0.0, 1.0, 0.0);
        mp_d = 64.0 - scene.cam_pos_time.y;
    } else {
        mp_n = normalize(mp_n);
    }
    float signed_d = dot(rel_pos, mp_n) - mp_d;
    vec3 mirrored_rel = rel_pos - 2.0 * signed_d * mp_n;
    gl_Position = scene.view_proj * vec4(mirrored_rel, 1.0);
}
