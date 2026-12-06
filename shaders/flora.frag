#version 460

layout(location = 0) in vec3 v_rel_pos;
layout(location = 1) in vec3 v_world_pos;
layout(location = 2) in vec3 v_normal;
layout(location = 3) in vec3 v_color;
layout(location = 4) in float v_ao;
layout(location = 5) in float v_translucency;
layout(location = 6) in vec3 v_uv_kind;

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

layout(set = 0, binding = 2) uniform sampler2DArrayShadow shadow_map;

layout(location = 0) out vec4 out_color;

float hash21(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

float noise2(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    float a = hash21(i);
    float b = hash21(i + vec2(1.0, 0.0));
    float c = hash21(i + vec2(0.0, 1.0));
    float d = hash21(i + vec2(1.0, 1.0));
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

// voxel_mesh.frag & volumetric_clouds.frag ile %100 senkron bulut gölgesi
float compute_cloud_shadow(vec3 world_pos, vec3 light_dir, float time) {
    float height_fade = smoothstep(2600.0, 1750.0, world_pos.y);
    if (height_fade <= 0.001) return 1.0;
    float t_up = max(2100.0 - world_pos.y, 0.0) / max(light_dir.y, 0.14);
    vec2 hit_xz = world_pos.xz + light_dir.xz * t_up + vec2(time * 28.0, time * 13.0);
    vec2 w = vec2(
        noise2(hit_xz * 0.00068 + vec2(5.2, -3.7)) - 0.5,
        noise2(hit_xz * 0.00068 + vec2(-8.1, 6.4)) - 0.5
    ) * 310.0;
    vec2 p = hit_xz + w;
    float macro = noise2(p * 0.00088) * 0.60
                + noise2(p * 0.00210 + vec2(17.3, -9.1)) * 0.28
                + noise2(p * 0.00480 + vec2(-5.4, 23.7)) * 0.12;
    float overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);
    float th = 0.41 - overcast * 0.23;
    float cover = smoothstep(th, th + 0.20, macro) * height_fade;
    return mix(1.0, 0.20, cover);
}

float sample_csm_flora(vec3 rel_pos, vec3 normal, vec3 light_dir, float dist) {
    if (scene.shadow_params.z < 0.5 || light_dir.y < 0.06 || dist > scene.shadow_params.y) {
        return 1.0;
    }
    int ci = (dist < scene.shadow_params.x * 0.90) ? 0 : 1;
    float n_bias = (ci == 0) ? 0.18 : 0.45;
    vec3 p_bias = rel_pos + normal * n_bias + light_dir * (n_bias * 0.35);
    vec4 ls = scene.light_vp[ci] * vec4(p_bias, 1.0);
    vec3 proj = ls.xyz / ls.w;
    vec2 uv = proj.xy * 0.5 + 0.5;
    float d = proj.z - ((ci == 0) ? 0.00022 : 0.00042);
    if (uv.x <= 0.002 || uv.x >= 0.998 || uv.y <= 0.002 || uv.y >= 0.998 || d <= 0.0 || d >= 1.0) {
        return 1.0;
    }
    float texel = scene.shadow_params.w * 1.2;
    if (dist > 48.0 || ci == 1) {
        float s = texture(shadow_map, vec4(uv, float(ci), d));
        return mix(1.0, s, smoothstep(0.06, 0.14, light_dir.y));
    }
    const vec2 ROT_OFF[4] = vec2[4](
        vec2(-0.65, -0.30),
        vec2( 0.65,  0.30),
        vec2(-0.30,  0.65),
        vec2( 0.30, -0.65)
    );
    float s = 0.0;
    for (int k = 0; k < 4; ++k) {
        s += texture(shadow_map, vec4(uv + ROT_OFF[k] * texel, float(ci), d));
    }
    return mix(1.0, s * 0.25, smoothstep(0.06, 0.14, light_dir.y));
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
    vec3 base_col = v_color;

    vec3 n = normalize(v_normal);
    if (!gl_FrontFacing) {
        n = -n;
    }

    vec3 sun_dir = normalize(scene.sun_dir_intensity.xyz);
    vec3 moon_dir = -sun_dir;
    bool is_day = (sun_dir.y >= 0.0);
    vec3 light_dir = is_day ? sun_dir : moon_dir;
    float day_t = smoothstep(-0.08, 0.22, sun_dir.y);
    float sunset_t = smoothstep(-0.12, 0.08, sun_dir.y) * (1.0 - smoothstep(0.14, 0.44, sun_dir.y));

    float dist = length(v_rel_pos);
    vec3 rd = v_rel_pos / max(dist, 0.001);

    float ndotl = max(dot(n, light_dir), 0.0);
    // Yaprak ve çimenlerden arkadan güneş süzülmesi (subsurface translucency!)
    float back_lit = pow(clamp(dot(rd, light_dir), 0.0, 1.0), 3.0) * v_translucency * 0.42;

    float csm = sample_csm_flora(v_rel_pos, n, light_dir, dist);
    float cld = (ndotl > 0.001 || back_lit > 0.001)
        ? compute_cloud_shadow(v_world_pos, light_dir, scene.cam_pos_time.w)
        : 1.0;
    float vis = csm * cld;

    vec3 sun_col = mix(vec3(1.05, 0.96, 0.84), vec3(1.12, 0.58, 0.30), sunset_t);
    vec3 moon_col = vec3(0.16, 0.22, 0.36);
    vec3 direct_col = mix(moon_col, sun_col, day_t) * scene.sun_dir_intensity.w;

    vec3 sky_amb = mix(vec3(0.035, 0.050, 0.095), vec3(0.32, 0.42, 0.56), day_t);
    vec3 ground_amb = mix(vec3(0.018, 0.024, 0.036), vec3(0.16, 0.20, 0.14), day_t);
    vec3 hemi_amb = mix(ground_amb, sky_amb, n.y * 0.5 + 0.5);

    // Çimen/Çalı/Sazlık Kök Gölgelemesi: su altı (KELP/CORAL, y < 63.8), canlılar (kind < 0) ve mantar/çiçek (kind >= 2) hariç!
    vec3 root_soil = mix(vec3(0.025, 0.022, 0.018), vec3(0.14, 0.11, 0.07), day_t);
    bool use_root_soil = (v_uv_kind.z > 0.5 && v_uv_kind.z < 1.5 && v_world_pos.y >= 63.8);
    float root_h = use_root_soil ? clamp(v_uv_kind.y, 0.0, 1.0) : 1.0;
    vec3 grounded_col = mix(root_soil, base_col, smoothstep(0.0, 0.52, root_h));
    float root_ao = mix(0.42, 1.0, smoothstep(0.0, 0.65, root_h)) * v_ao;

    // Dinamik kar örtüsü ve yağmur ıslaklığı (su üstü sabit bitki/kaya türleri için)
    float dyn_wet = 0.0;
    if (v_world_pos.y > 64.12 && v_uv_kind.z >= -0.5) {
        float snow_mask = 0.0;
        float dyn_snow = scene.weather_params.w;
        if (dyn_snow > 0.01 && n.y > 0.15) {
            float sn_n = noise2(v_world_pos.xz * 0.45) * 0.6 + noise2(v_world_pos.xz * 1.8) * 0.4;
            snow_mask = smoothstep(1.0 - dyn_snow * 1.15, 1.12 - dyn_snow * 0.85, sn_n)
                      * smoothstep(0.15, 0.55, n.y)
                      * smoothstep(0.45, 0.85, v_ao);
            grounded_col = mix(grounded_col, vec3(0.91, 0.94, 0.99), snow_mask * 0.88);
        }
        dyn_wet = scene.weather_params.z * (1.0 - snow_mask) * smoothstep(0.42, 0.75, v_ao);
        grounded_col *= mix(1.0, 0.72, dyn_wet * 0.75);
    }

    // Gece Purkinje tonlaması (voxel_mesh.frag ile uyumlu)
    float luma = dot(grounded_col, vec3(0.2126, 0.7152, 0.0722));
    vec3 night_col = mix(grounded_col, vec3(luma) * vec3(0.74, 0.86, 1.15), 0.62);
    vec3 eff_col = mix(night_col, grounded_col, day_t);

    float lightning = scene.wind_params.w * smoothstep(0.35, 0.75, v_ao);
    vec3 lit = eff_col * (hemi_amb * root_ao + direct_col * (ndotl * 0.95 + back_lit) * vis + vec3(0.55, 0.72, 1.0) * lightning * (0.35 + 0.65 * max(n.y, 0.15)));
    if (dyn_wet > 0.01) {
        vec3 half_w = normalize(light_dir - rd);
        float w_sp = pow(max(dot(n, half_w), 0.0), 48.0) * dyn_wet * vis;
        lit += direct_col * w_sp * 0.35;
    }
    if (v_world_pos.y < 64.0) {
        float uw_d = clamp((64.0 - v_world_pos.y) / 28.0, 0.0, 1.0);
        lit = mix(lit, lit * vec3(0.42, 0.78, 0.88), uw_d * 0.75);
    }
    if (v_uv_kind.z < -3.5) {
        // Ateşböceği: gece/alacakaranlıkta güçlü sıcak sarı-yeşil emisyon parıltısı, gündüz hafif
        float night_boost = mix(0.30, 3.2, 1.0 - day_t);
        vec3 firefly_glow = mix(vec3(0.68, 1.00, 0.22), vec3(1.00, 0.92, 0.36), v_ao);
        lit = firefly_glow * (0.35 + 2.5 * v_ao) * night_boost;
    }

    // Yükseklik Sisi (Height Fog) + mesafe atmosfer sisi (`voxel_mesh.frag` ile uyumlu)
    float h_falloff = exp(-max(v_world_pos.y - 64.0, 0.0) * 0.0042);
    float fog_f = 1.0 - exp(-max(dist - 36.0, 0.0) * scene.fog_color_density.w * (0.85 + 0.55 * h_falloff));
    vec3 col = mix(lit, scene.fog_color_density.xyz, clamp(fog_f, 0.0, 0.88));

    col = aces_tonemap(col * 1.05);
    col = pow(col, vec3(1.0 / 2.2));
    out_color = vec4(col, 1.0);
}
