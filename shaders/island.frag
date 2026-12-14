#version 460

layout(location = 0) in vec3 v_rel_pos;
layout(location = 1) in vec3 v_world_pos;
layout(location = 2) in vec3 v_tex_pos;
layout(location = 3) in vec3 v_color;
layout(location = 4) in float v_ao;
layout(location = 5) flat in uint v_normal_idx;
layout(location = 6) flat in uint v_mat_flags;
layout(location = 7) flat in float v_voxel_m;

layout(set = 0, binding = 0) uniform SceneUBO {
    mat4 view_proj;
    mat4 inv_view_proj;
    vec4 cam_pos_time;
    vec4 sun_dir_hud;
    vec4 screen_params;
} scene;

layout(location = 0) out vec4 out_color;

const vec3 NORMALS[6] = vec3[6](
    vec3( 1.0,  0.0,  0.0),
    vec3(-1.0,  0.0,  0.0),
    vec3( 0.0,  1.0,  0.0),
    vec3( 0.0, -1.0,  0.0),
    vec3( 0.0,  0.0,  1.0),
    vec3( 0.0,  0.0, -1.0)
);

float hash31(ivec3 p) {
    uvec3 q = uvec3(p) * uvec3(1597334673u, 3812015801u, 2798796415u);
    uint n = (q.x ^ q.y ^ q.z) * 1597334673u;
    return float(n & 0x00FFFFFFu) / float(0x01000000u);
}

vec3 aces_tonemap(vec3 x) {
    const float a = 2.51;
    const float b = 0.03;
    const float c = 2.43;
    const float d = 0.59;
    const float e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), 0.0, 1.0);
}

void main() {
    vec3 n = NORMALS[min(v_normal_idx, 5u)];
    uint mat_id = v_mat_flags & 0xFFu;
    bool is_water = ((v_mat_flags >> 8u) & 1u) != 0u;

    float dist = length(v_rel_pos);
    vec3 view_dir = -v_rel_pos / max(dist, 0.001);
    vec3 sun_dir = normalize(scene.sun_dir_hud.xyz);
    float time = scene.cam_pos_time.w;

    // Ufuk sis rengi (Lay of the Land sakin turkuaz-mavi ufuk)
    vec3 fog_col = vec3(0.56, 0.78, 0.88);
    float fog_t = 1.0 - exp(-pow(dist / 760.0, 1.85));
    fog_t = clamp(fog_t, 0.0, 0.94);

    if (is_water) {
        // Sakin turkuaz-zümrüt ada denizi ve berrak dere yüzeyi
        vec2 wp = v_world_pos.xz;
        float w1 = sin(wp.x * 0.42 + time * 1.45 + cos(wp.y * 0.35 - time * 1.1));
        float w2 = cos(wp.y * 0.52 - time * 1.25 + sin(wp.x * 0.31 + time * 0.9));
        vec3 wn = normalize(vec3((w1 + w2) * 0.035, 1.0, (w1 - w2) * 0.035));

        float fres = pow(1.0 - max(dot(wn, view_dir), 0.0), 4.0);
        vec3 shallow_col = vec3(0.08, 0.52, 0.56);
        vec3 deep_col = vec3(0.03, 0.24, 0.38);
        float r_island = length(wp);
        float open_sea = smoothstep(380.0, 560.0, r_island);
        vec3 water_base = mix(shallow_col, deep_col, open_sea * 0.65);

        vec3 sky_refl = mix(vec3(0.42, 0.74, 0.88), vec3(0.76, 0.89, 0.96), clamp(fres, 0.0, 1.0));
        vec3 half_v = normalize(sun_dir + view_dir);
        float spec = pow(max(dot(wn, half_v), 0.0), 96.0) * 1.35;

        vec3 col = mix(water_base, sky_refl, clamp(0.14 + fres * 0.72, 0.0, 0.92))
                 + vec3(1.0, 0.95, 0.82) * spec;
        col = mix(col, fog_col, fog_t);
        vec3 srgb = pow(aces_tonemap(col), vec3(1.0 / 2.2));
        float alpha = clamp(0.76 + fres * 0.20 + open_sea * 0.14, 0.72, 0.96);
        out_color = vec4(srgb, alpha);
        return;
    }

    // Saf mikro-voksel renk + küp bazlı hafif ton kırılımı + yakın kenar pahı (bevel)
    vec3 base_srgb = v_color;
    ivec3 cell = ivec3(floor(v_world_pos / max(v_voxel_m, 0.125) - n * 0.25));
    float rnd = hash31(cell);
    base_srgb *= (0.94 + 0.12 * rnd);

    // Makro çayır / kaya yumuşak renk dalgası
    float macro = sin(v_world_pos.x * 0.035) * cos(v_world_pos.z * 0.035) * 0.5 + 0.5;
    if (mat_id == 1u || mat_id == 2u) {
        base_srgb = mix(base_srgb * vec3(0.90, 0.94, 0.84), base_srgb * vec3(1.06, 1.02, 0.90), macro);
    } else if (mat_id == 4u || mat_id == 5u) {
        float strata = sin(v_world_pos.y * 0.55 + macro * 2.5) * 0.07;
        base_srgb *= (1.0 + strata);
    }

    // Yakın 12.5/25 cm küplerde ince kenar pahı
    float bevel_fade = (1.0 - smoothstep(10.0, 26.0, dist)) * (1.0 - smoothstep(0.18, 0.45, v_voxel_m));
    float ao = pow(clamp(v_ao, 0.38, 1.0), 1.25);
    if (bevel_fade > 0.01) {
        vec3 fv = fract(v_tex_pos);
        vec3 ed = min(fv, 1.0 - fv);
        float min_e = abs(n.y) > 0.5 ? min(ed.x, ed.z) : (abs(n.x) > 0.5 ? min(ed.y, ed.z) : min(ed.x, ed.y));
        float edge_dark = (1.0 - smoothstep(0.0, 0.10, min_e)) * bevel_fade;
        ao *= mix(1.0, 0.88, edge_dark);
    }

    vec3 albedo = pow(clamp(base_srgb, 0.0, 1.0), vec3(2.2));
    float ndotl = max(dot(n, sun_dir), 0.0);
    // Doğal güneş + gökyüzü/yer yarımküre ortam ışığı
    vec3 sun_light = vec3(1.22, 1.12, 0.96) * ndotl;
    vec3 sky_amb = mix(vec3(0.18, 0.22, 0.24), vec3(0.36, 0.50, 0.66), n.y * 0.5 + 0.5);
    vec3 lit = albedo * (sun_light + sky_amb) * ao;

    // Ufuk sis harmanlaması
    lit = mix(lit, fog_col, fog_t);
    vec3 srgb = pow(aces_tonemap(lit), vec3(1.0 / 2.2));
    out_color = vec4(srgb, 1.0);
}
