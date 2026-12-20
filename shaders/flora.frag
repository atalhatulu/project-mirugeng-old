#version 460
layout(early_fragment_tests) in;

layout(location = 0) in vec3 v_rel_pos;
layout(location = 1) in vec3 v_world_pos;
layout(location = 2) in vec3 v_normal;
layout(location = 3) in vec3 v_color;
layout(location = 4) in float v_ao;
layout(location = 5) in float v_translucency;
layout(location = 6) in vec3 v_uv_kind;
layout(location = 7) in vec4 v_local_vox;
layout(location = 8) in vec3 v_local_norm;
layout(location = 9) flat in vec3 v_local_axis_x;
layout(location = 10) flat in vec3 v_local_axis_z;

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
    vec4 cloud_params; // x: mode, y: min_y, z: max_y, w: coverage
    vec4 gi_origin_cell;
    vec4 mirror_plane;
    vec4 rt_origin_cell;
    vec4 foliage_params;       // x: yumusak bitki modu (0=keskin A, 1=yumusak B), y: wrap diffuse, z: thin-foliage SSS, w: desaturasyon
    vec4 chop_params;          // xyz: kesilen agacin kok dunya konumu, w: kesim ilerlemesi 0..1
    vec4 chop_hit;             // xyz: son vurus dunya konumu, w: ayrilmis
} scene;

layout(set = 0, binding = 2) uniform sampler2DArrayShadow shadow_map;
layout(set = 0, binding = 12) uniform samplerCube env_cube_tex;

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

// Yumuşak voksel normali (yerel uzay): hücre kenarına yaklaştıkça normali yan yüze doğru döndürür.
vec3 voxel_round_offset(vec3 geo_n_local, vec3 cell_f, float rb) {
    vec3 an = abs(geo_n_local);
    vec3 off = vec3(0.0);
    if (an.x > 0.5) {
        float ey = min(cell_f.y, 1.0 - cell_f.y);
        float ez = min(cell_f.z, 1.0 - cell_f.z);
        off.y = sign(cell_f.y - 0.5) * sqrt(max(0.0, 1.0 - (ey / rb) * (ey / rb)));
        off.z = sign(cell_f.z - 0.5) * sqrt(max(0.0, 1.0 - (ez / rb) * (ez / rb)));
    } else if (an.y > 0.5) {
        float ex = min(cell_f.x, 1.0 - cell_f.x);
        float ez = min(cell_f.z, 1.0 - cell_f.z);
        off.x = sign(cell_f.x - 0.5) * sqrt(max(0.0, 1.0 - (ex / rb) * (ex / rb)));
        off.z = sign(cell_f.z - 0.5) * sqrt(max(0.0, 1.0 - (ez / rb) * (ez / rb)));
    } else {
        float ex = min(cell_f.x, 1.0 - cell_f.x);
        float ey = min(cell_f.y, 1.0 - cell_f.y);
        off.x = sign(cell_f.x - 0.5) * sqrt(max(0.0, 1.0 - (ex / rb) * (ex / rb)));
        off.y = sign(cell_f.y - 0.5) * sqrt(max(0.0, 1.0 - (ey / rb) * (ey / rb)));
    }
    return off;
}

// Su altı bitkileri için çift-katmanlı Voronoi + dalga girişimli kostik ağı
float flora_caustic_voronoi(vec2 p, float t) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    float d1 = 8.0;
    float d2 = 8.0;
    for (int y = -1; y <= 1; ++y) {
        for (int x = -1; x <= 1; ++x) {
            vec2 g = vec2(float(x), float(y));
            vec2 o = vec2(hash21(i + g), hash21(i + g + vec2(37.2, 91.7)));
            vec2 r = g + 0.5 + 0.40 * sin(o * 6.2831853 + t * 1.15) - f;
            float d = dot(r, r);
            if (d < d1) {
                d2 = d1;
                d1 = d;
            } else if (d < d2) {
                d2 = d;
            }
        }
    }
    float edge = sqrt(d2) - sqrt(d1);
    return pow(clamp(1.0 - edge * 2.15, 0.0, 1.0), 2.8);
}

// voxel_mesh.frag & volumetric_clouds.frag ile %100 senkron bulut gölgesi
float compute_cloud_shadow(vec3 world_pos, vec3 light_dir, float time) {
    if (scene.cloud_params.x < 0.5) return 1.0;
    float cloud_mid_y = 0.5 * (scene.cloud_params.y + scene.cloud_params.z);
    float fade_lo = max(scene.cloud_params.y + 15.0, 180.0);
    float fade_hi = scene.cloud_params.z + 40.0;
    float height_fade = smoothstep(fade_hi, fade_lo, world_pos.y);
    if (height_fade <= 0.001) return 1.0;
    float t_up = max(cloud_mid_y - world_pos.y, 0.0) / max(light_dir.y, 0.14);
    const vec2 wind_vel = vec2(22.0, 10.0);
    vec2 hit_xz = world_pos.xz + light_dir.xz * t_up + wind_vel * time;
    vec2 w = vec2(
        noise2(hit_xz * 0.00145 + vec2(5.2, -3.7)) - 0.5,
        noise2(hit_xz * 0.00145 + vec2(-8.1, 6.4)) - 0.5
    ) * 145.0;
    vec2 p = hit_xz + w;
    float macro = noise2(p * 0.00195) * 0.54
                + noise2(p * 0.00440 + vec2(17.3, -9.1)) * 0.30
                + noise2(p * 0.00960 + vec2(-5.4, 23.7)) * 0.16;
    float overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);
    float eff_cov = clamp(scene.cloud_params.w + overcast * 0.16, 0.05, 0.96);
    float th = (1.0 - eff_cov * 0.82) - overcast * 0.12;
    float cover = smoothstep(th - 0.04, th + 0.20, macro) * height_fade;
    return mix(1.0, 0.24, cover);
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
    float texel = scene.shadow_params.w * 1.38;
    if (dist > 48.0 || ci == 1) {
        vec2 o = vec2(texel * 0.45);
        float s = (texture(shadow_map, vec4(uv + vec2(-o.x, -o.y), float(ci), d))
                 + texture(shadow_map, vec4(uv + vec2( o.x,  o.y), float(ci), d))) * 0.5;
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

void main() {
    if (scene.screen_hud_params.z < -0.5) {
        vec3 mp_n = scene.mirror_plane.xyz;
        if (dot(mp_n, mp_n) >= 0.25 && dot(v_rel_pos, normalize(mp_n)) < scene.mirror_plane.w - 0.04) {
            discard;
        }
    }
    vec3 base_col = v_color;
    float dist_pre = length(v_rel_pos);
    float fol_soft = scene.foliage_params.x;
    float fol_wrap_w = scene.foliage_params.y;
    float fol_trans = scene.foliage_params.z;
    float fol_desat = scene.foliage_params.w;
    bool is_atomic_tree_f = (v_uv_kind.z > 5.5 && v_uv_kind.z < 6.5);
    bool is_solid_prop_f = (v_uv_kind.z > 6.5 && v_uv_kind.z < 7.5);
    if (is_atomic_tree_f && (dist_pre < 58.0 || abs(scene.planet_seed_params.z - 1.0) < 0.25)) {
        vec3 ln = normalize(v_local_norm);
        vec3 vox_cell = floor(v_local_vox.xyz - ln * 0.25);
        vec3 frac_d = fract(v_local_vox.xyz);
        vec3 ed = min(frac_d, 1.0 - frac_d);
        float min_ed = (abs(ln.y) > 0.5) ? min(ed.x, ed.z) : ((abs(ln.x) > 0.5) ? min(ed.y, ed.z) : min(ed.x, ed.y));
        if (abs(scene.planet_seed_params.z - 1.0) < 0.25) {
            // V (LOD Hata Ayıklama) modu: dokunulmamış ağaçlar da voxel_mesh.frag ile birebir aynı 6.25 cm voksel ızgarasını gösterir!
            float dbg_rnd = fract(sin(dot(vox_cell, vec3(12.9898, 78.233, 37.719))) * 43758.5453) * 2.0 - 1.0;
            float grid_line = mix(0.62, 1.0, smoothstep(0.0, 0.08, min_ed));
            base_col = clamp(base_col * (0.92 + 0.16 * dbg_rnd) * grid_line, 0.0, 1.0);
        } else {
            // GORSEL_DIL: zengin 6.25 cm dokunsal küp kırılımı (kabuk çizgileri + yaprak ton derinliği)
            if (v_translucency < 0.20) {
                vec3 bark_cell = vec3(vox_cell.x, floor(vox_cell.y * 0.35), vox_cell.z);
                float h_grain = fract(sin(dot(bark_cell, vec3(127.1, 311.7, 74.7))) * 43758.5453) * 2.0 - 1.0;
                float bark_val = 1.0 + h_grain * 0.20;
                vec3 bark_hue = mix(vec3(0.90, 0.92, 0.98), vec3(1.10, 0.96, 0.84), h_grain * 0.5 + 0.5);
                base_col = clamp(base_col * bark_val * bark_hue, 0.01, 1.0);
            } else {
                float h_val = fract(sin(dot(vox_cell, vec3(12.9898, 78.233, 37.719))) * 43758.5453) * 2.0 - 1.0;
                float h_hue = fract(sin(dot(vox_cell, vec3(93.989, 67.345, 41.231))) * 43758.5453);
                // Yumuşak mod: keskin 6.25 cm'lik voksel beneklerini bırak, dünya-uzayında
                // akışkan düşük frekanslı yaprak ton dalgasına geç (komşu küpler kaynaşır).
                float soft_n = noise2(v_world_pos.xz * 2.6 + vec2(v_world_pos.y * 1.9, -v_world_pos.y * 1.3));
                float soft_h = noise2(v_world_pos.xz * 1.1 + vec2(7.3, 4.1) + v_world_pos.y * 2.2);
                h_val = mix(h_val, (soft_n - 0.5) * 2.0, fol_soft);
                h_hue = mix(h_hue, soft_h, fol_soft);
                vec3 leaf_shift = mix(vec3(0.88, 0.96, 1.04), vec3(1.12, 1.03, 0.84), h_hue);
                leaf_shift = mix(vec3(1.0), leaf_shift, mix(1.0, 0.45, fol_soft));
                base_col = clamp(base_col * (1.0 + h_val * mix(0.18, 0.035, fol_soft)) * leaf_shift, 0.01, 1.0);
            }
        }
    } else if (is_solid_prop_f || (v_uv_kind.z >= -0.05 && v_uv_kind.z < 2.5)) {
        // 6.25 cm tam-küp hizalı temiz voksel kırılımı (-ln*0.25 -> sıfır yüzey/kenar texture kayması!)
        vec3 ln = normalize(v_local_norm);
        vec3 gcell = floor(v_local_vox.xyz - ln * 0.25);
        float gh = fract(sin(dot(gcell, vec3(12.9898, 78.233, 37.719))) * 43758.5453) * 2.0 - 1.0;
        float g_hue = fract(sin(dot(gcell, vec3(93.989, 67.345, 41.231))) * 43758.5453);
        if (abs(scene.planet_seed_params.z - 1.0) < 0.25) {
            vec3 frac_d = fract(v_local_vox.xyz);
            vec3 ed = min(frac_d, 1.0 - frac_d);
            float min_ed = (abs(ln.y) > 0.5) ? min(ed.x, ed.z) : ((abs(ln.x) > 0.5) ? min(ed.y, ed.z) : min(ed.x, ed.y));
            float grid_line = mix(0.62, 1.0, smoothstep(0.0, 0.08, min_ed));
            base_col = clamp(base_col * (0.92 + 0.16 * gh) * grid_line, 0.0, 1.0);
        } else if (is_solid_prop_f) {
            // Kaya, devrilmiş kütük ve mantar: net 6.25 cm mineral/kabuk ton kırılımı
            vec3 prop_shift = mix(vec3(0.93, 0.96, 1.03), vec3(1.06, 1.01, 0.93), g_hue);
            base_col = clamp(base_col * (1.0 + gh * 0.14) * prop_shift, 0.01, 1.0);
        } else {
            // Çimen, eğrelti, çiçek, sazlık: 6.25 cm yaprak ton & hafif soğuk/sıcak yeşil kırılımı.
            // Yumuşak modda voksel-başı hash benekleri dünya-uzayı yumuşak ton dalgasına dönüşür.
            float soft_n = noise2(v_world_pos.xz * 2.8 + vec2(v_world_pos.y * 1.6, -v_world_pos.y * 2.2));
            float soft_h = noise2(v_world_pos.xz * 1.2 + vec2(3.7, 9.4) + v_world_pos.y * 1.8);
            float gh_eff = mix(gh, (soft_n - 0.5) * 2.0, fol_soft);
            float g_hue_eff = mix(g_hue, soft_h, fol_soft);
            vec3 foliage_shift = mix(vec3(0.92, 0.97, 1.02), vec3(1.08, 1.02, 0.90), g_hue_eff);
            foliage_shift = mix(vec3(1.0), foliage_shift, mix(1.0, 0.40, fol_soft));
            base_col = clamp(base_col * (1.0 + gh_eff * mix(0.12, 0.030, fol_soft)) * foliage_shift, 0.01, 1.0);
        }
    }

    // Ağaç kesim hasarı: ilerleme %'sine göre gövde voksel renkleri çatlar, koyulaşır ve açık ahşap görünür.
    if (is_atomic_tree_f && scene.chop_params.w > 0.0005) {
        vec3 root = scene.chop_params.xyz;
        float prog = clamp(scene.chop_params.w, 0.0, 1.0);
        vec3 hit = scene.chop_hit.xyz;
        vec3 lgeo = normalize(v_local_norm);
        vec3 lcell = floor(v_local_vox.xyz - lgeo * 0.25);
        float r_xz = length(v_world_pos.xz - root.xz);
        float dy = abs(v_world_pos.y - hit.y);
        float reach = 0.75 + prog * 2.4;
        bool on_trunk = r_xz < 1.15 && v_world_pos.y > root.y - 0.25 && dy < reach;
        bool bark = v_translucency < 0.20;
        if (on_trunk && bark) {
            float h1 = fract(sin(dot(lcell, vec3(12.9898, 78.233, 37.719))) * 43758.5453);
            float h2 = fract(sin(dot(lcell, vec3(93.989, 67.345, 41.231))) * 43758.5453);
            float near_f = 1.0 - clamp(dy / max(reach, 0.001), 0.0, 1.0);
            float score = h1 * 0.62 + near_f * 0.38;
            float broken = 1.0 - smoothstep(prog - 0.10, prog + 0.04, score);
            broken *= smoothstep(0.0, 0.02, prog);
            vec3 inner_wood = mix(vec3(0.46, 0.35, 0.22), vec3(0.62, 0.50, 0.34), h2);
            vec3 char_col = vec3(0.11, 0.075, 0.045);
            vec3 crack_col = mix(inner_wood, char_col, step(0.74, h2));
            base_col = mix(base_col, crack_col, broken * 0.86);
            // Voxel içi ince çatlak/kenar gölgesi
            vec3 cell_f = fract(v_local_vox.xyz);
            vec3 ed = min(cell_f, 1.0 - cell_f);
            float min_ed = (abs(lgeo.y) > 0.5) ? min(ed.x, ed.z)
                         : ((abs(lgeo.x) > 0.5) ? min(ed.y, ed.z) : min(ed.x, ed.y));
            float crack_line = (1.0 - smoothstep(0.0, 0.13, min_ed)) * step(0.40, h2);
            base_col *= 1.0 - 0.40 * broken * crack_line;
            // Henüz çatlamamış gövde kısmında da hafif solma/gerilme belirtisi
            base_col = mix(base_col, base_col * vec3(0.86, 0.88, 0.88), prog * 0.32 * (1.0 - broken));
        }
    }

    vec3 n = normalize(v_normal);
    if (!gl_FrontFacing) {
        n = -n;
    }
    bool is_ground_foliage = (!is_atomic_tree_f && !is_solid_prop_f && v_uv_kind.z >= 0.5 && v_uv_kind.z < 1.5);
    bool is_atomic_tree_leaf = is_atomic_tree_f && v_translucency > 0.20;
    bool is_foliage_surface = is_ground_foliage || is_atomic_tree_leaf || (v_uv_kind.z >= -0.05 && v_uv_kind.z < 2.5);
    float fol_soft_mask = fol_soft * (is_foliage_surface ? 1.0 : 0.0);
    bool static_voxel_geo = is_atomic_tree_f || is_solid_prop_f || (v_uv_kind.z >= -0.05 && v_uv_kind.z < 2.5);
    if (fol_soft > 0.001 && static_voxel_geo) {
        // Yumuşak mod: her voksel küpünü yuvarlak köşeli göster (köşe/kenar çizgileri görünmez olur).
        vec3 lg = normalize(v_local_norm);
        vec3 cell_f = v_local_vox.xyz - floor(v_local_vox.xyz - lg * 0.25);
        vec3 off_l = voxel_round_offset(lg, cell_f, 0.46);
        vec3 axis_y = cross(v_local_axis_z, v_local_axis_x);
        vec3 off_w = v_local_axis_x * off_l.x + axis_y * off_l.y + v_local_axis_z * off_l.z;
        float round_w = fol_soft * 0.92 * exp(-dist_pre * 0.030);
        n = normalize(n + off_w * round_w);
    }
    // Çimen ve eğrelti aydınlatma normalini zemin normaline (0,1,0) doğru yumuşat:
    // böylece yer örtüsü zeminin ışığı ve gölgesiyle tek parça gibi kaynaşır (yapıştırılmış kutu gibi durmaz!).
    vec3 n_lit = is_ground_foliage ? normalize(mix(n, vec3(0.0, 1.0, 0.0), mix(0.58, 0.86, fol_soft))) : n;
    if (is_foliage_surface && fol_soft > 0.001) {
        // Sert dik yaprak yüzü normallerini yumuşak taç normaline doğru yuvarla.
        n_lit = normalize(mix(n_lit, normalize(vec3(n_lit.x * 0.45, n_lit.y + 0.55, n_lit.z * 0.45)), 0.42 * fol_soft));
    }

    vec3 sun_dir = normalize(scene.sun_dir_intensity.xyz);
    vec3 moon_dir = -sun_dir;
    bool is_day = (sun_dir.y >= 0.0);
    vec3 light_dir = is_day ? sun_dir : moon_dir;
    float day_t = smoothstep(-0.08, 0.22, sun_dir.y);
    float sunset_t = smoothstep(-0.12, 0.08, sun_dir.y) * (1.0 - smoothstep(0.14, 0.44, sun_dir.y));

    float dist = length(v_rel_pos);
    vec3 rd = v_rel_pos / max(dist, 0.001);

    float ndotl_raw = dot(n_lit, light_dir);
    float ndotl = max(ndotl_raw, 0.0);
    if (fol_soft_mask > 0.001) {
        float wrapped = max((ndotl_raw + fol_wrap_w) / (1.0 + fol_wrap_w), 0.0);
        ndotl = mix(ndotl, wrapped, fol_soft_mask);
    }
    // Yaprak ve ladin iğnelerinden arkadan sıcak güneş süzülmesi (thin-foliage backlit translucency)
    float fol_tip_mask = is_ground_foliage
        ? mix(0.40, 1.0, smoothstep(0.20, 0.95, clamp(v_uv_kind.y, 0.0, 1.0)))
        : 1.0;
    float back_lit = pow(clamp(dot(rd, light_dir), 0.0, 1.0), mix(2.4, 1.75, fol_soft_mask))
        * v_translucency * mix(0.88, 0.55, fol_soft_mask) * fol_tip_mask;

    float csm = sample_csm_flora(v_rel_pos, n, light_dir, dist);
    float cld = (scene.shadow_params.z > 0.5)
        ? compute_cloud_shadow(v_world_pos, light_dir, scene.cam_pos_time.w)
        : 1.0;
    float vis = csm * mix(0.32, 1.0, cld);

    vec3 sun_col = mix(vec3(1.06, 0.96, 0.80), vec3(1.12, 0.58, 0.26), sunset_t);
    vec3 moon_col = vec3(0.34, 0.52, 0.90);
    float active_int = is_day
        ? scene.sun_dir_intensity.w * 1.18 * smoothstep(0.0, 0.14, sun_dir.y)
        : 0.165 * smoothstep(0.0, 0.18, -sun_dir.y);
    vec3 direct_col = (is_day ? sun_col : moon_col) * active_int;

    float overcast_f = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);
    // Soğuk, dengeli Kuzey/Alp ortam ışığı (voxel_mesh.frag ile %100 senkron, yüksek yönlü güneş kontrastı)
    vec3 sky_day_f = mix(vec3(0.30, 0.48, 0.78), vec3(0.46, 0.42, 0.54), sunset_t * 0.50);
    vec3 ground_day_f = mix(vec3(0.15, 0.20, 0.24), vec3(0.21, 0.19, 0.22), sunset_t * 0.40) * 0.96;
    vec3 sky_amb = mix(vec3(0.018, 0.032, 0.072), sky_day_f, day_t);
    vec3 ground_amb = mix(vec3(0.008, 0.012, 0.024), ground_day_f, day_t);
    vec3 overcast_sky_f = mix(vec3(0.020, 0.030, 0.054), vec3(0.36, 0.42, 0.50), day_t);
    vec3 overcast_ground_f = mix(vec3(0.010, 0.014, 0.024), vec3(0.20, 0.23, 0.26), day_t);
    sky_amb = mix(sky_amb, overcast_sky_f, overcast_f * 0.48);
    ground_amb = mix(ground_amb, overcast_ground_f, overcast_f * 0.48);
    vec3 hemi_amb = mix(ground_amb, sky_amb, n_lit.y * 0.5 + 0.5) * mix(0.48, mix(0.52, 0.74, overcast_f), day_t);
    float bounce_f = max(dot(n_lit, normalize(vec3(-light_dir.x, 0.32, -light_dir.z))), 0.0);
    vec3 cool_bounce_f = is_day ? mix(sun_col, vec3(0.76, 0.88, 1.04), 0.45) : moon_col;
    hemi_amb += cool_bounce_f * bounce_f * (is_day ? mix(0.11, 0.06, overcast_f) : 0.028);
    vec3 cld_tint = mix(vec3(0.92, 0.95, 1.04), vec3(1.0), cld);
    hemi_amb *= mix(0.84, 1.0, cld) * mix(vec3(1.0), cld_tint, day_t);
    if (fol_soft_mask > 0.001) {
        // Ground bounce / yükseltilmiş ortam tabanı: gölgedeki çimen dipleri sert kahveye düşmesin.
        vec3 fol_bounce = mix(vec3(0.10, 0.12, 0.07), vec3(0.18, 0.20, 0.11), day_t);
        float fol_up = clamp(n_lit.y * 0.5 + 0.70, 0.40, 1.0);
        hemi_amb += (fol_bounce * (0.55 + 0.45 * overcast_f) + hemi_amb * 0.10) * fol_soft_mask * fol_up;
    }

    bool is_placed_solid = (v_uv_kind.z > 3.5 && v_uv_kind.z < 4.5);
    bool is_placed_emissive = (v_uv_kind.z > 4.5 && v_uv_kind.z < 5.5);
    if (v_color.r < -0.4) {
        // Krom / Ayna Fizik Küresi: gerçek 360° Çevre Cubemap'i (`env_cube_tex`) + güneş & nokta ışığı specular parıltısı
        vec3 refl_d = normalize(reflect(rd, n));
        vec3 env_c = max(texture(env_cube_tex, refl_d).rgb, vec3(0.0));
        float fres_c = mix(0.68, 1.0, pow(1.0 - max(dot(n, -rd), 0.0), 4.0));
        vec3 chrome_col = env_c * fres_c * vec3(0.95, 0.97, 1.00);
        vec3 h_sun = normalize(light_dir - rd);
        float sp_sun = pow(max(dot(n, h_sun), 0.0), 120.0) * vis * active_int * 1.4;
        chrome_col += direct_col * sp_sun;
        int n_pl = int(clamp(scene.point_light_meta.x, 0.0, 32.0));
        for (int li = 0; li < n_pl; ++li) {
            vec4 pr = scene.point_lights_pos_rad[li];
            vec4 ci = scene.point_lights_col_int[li];
            vec3 to_l = pr.xyz - v_rel_pos;
            float ld = length(to_l);
            if (ld < pr.w && ld > 0.001) {
                vec3 ldir = to_l / ld;
                vec3 hl = normalize(ldir - rd);
                float att = pow(1.0 - ld / pr.w, 1.6);
                chrome_col += ci.rgb * ci.w * pow(max(dot(n, hl), 0.0), 64.0) * att * 0.85;
            }
        }
        out_color = vec4(chrome_col, 1.0);
        return;
    }
    if (v_color.r > 2.0) {
        // Hareketli Sıcak Lumen Işık Topu (`GlowOrb`): parlak çekirdek + sıcak altın halo
        float fres_g = pow(1.0 - max(dot(n, -rd), 0.0), 2.2);
        vec3 glow_c = mix(vec3(3.4, 2.95, 2.05), vec3(2.8, 1.45, 0.45), fres_g * 0.7);
        out_color = vec4(glow_c, 1.0);
        return;
    }
    if (is_placed_emissive) {
        float pulse = 0.94 + 0.08 * sin(scene.cam_pos_time.w * 7.2 + v_world_pos.x * 2.1 + v_world_pos.z * 1.9);
        vec3 em_lin = pow(clamp(v_color, 0.0, 1.5), vec3(2.15)) * 2.85 * pulse;
        out_color = vec4(em_lin, 1.0);
        return;
    }
    if (is_placed_solid) {
        // 1 m tek parça atomik blok üzerinde 8x8 mikro-voksel doku kırılımı (bir sürü nesne değil, tek nesne!)
        vec2 face_uv = (abs(n.y) > 0.5) ? v_world_pos.xz : ((abs(n.x) > 0.5) ? v_world_pos.zy : v_world_pos.xy);
        vec2 cell_id = floor(face_uv * 8.0);
        float tile_var = (hash21(cell_id) - 0.5) * 0.14;
        vec2 cell_f = fract(face_uv * 8.0);
        float seam = smoothstep(0.0, 0.08, min(min(cell_f.x, 1.0 - cell_f.x), min(cell_f.y, 1.0 - cell_f.y)));
        base_col = clamp(v_color * (0.93 + 0.07 * seam + tile_var), 0.02, 1.0);
    }

    bool cam_in_water = (scene.planet_seed_params.w < -0.5);
    bool in_underwater_flora = (v_world_pos.y < 64.0)
        || (cam_in_water && v_world_pos.y < scene.cam_pos_time.y + 8.0);

    // Zeminle Bütünleşme (Terrain Grounding):
    // 1. Çimen/eğrelti/sazlık: voxel_mesh.frag ile BİREBİR aynı dünya-uzayı makro çayır renk dalgasını (macro_g) alır;
    //    kök tabanı kahverengi yerine zeminin kendi koyu orman yeşili + güçlü temas gölgesiyle (contact AO) kaynaşır.
    // 2. Kayalar ve devrilmiş kütükler: zemine değen alt 2 vokselde güçlü temas gölgesi (contact shadow) alır.
    vec3 grounded_col = base_col;
    float root_ao = max(v_ao, 0.42);
    if (is_ground_foliage && v_world_pos.y >= 63.8 && !in_underwater_flora) {
        vec2 gp = v_world_pos.xz;
        float macro_g = noise2(gp * 0.048) * 0.62 + noise2(gp * 0.16) * 0.38;
        vec3 terrain_grass = vec3(54.0 / 255.0, 70.0 / 255.0, 52.0 / 255.0);
        vec3 meadow_deep = terrain_grass * vec3(0.72, 0.80, 0.72);
        vec3 meadow_sun = terrain_grass * vec3(1.06, 1.10, 0.90);
        vec3 terrain_col = mix(meadow_deep, terrain_grass, smoothstep(0.24, 0.70, macro_g));
        terrain_col = mix(terrain_col, meadow_sun, smoothstep(0.58, 0.90, macro_g) * 0.44);

        float root_h = clamp(v_uv_kind.y, 0.0, 1.0);
        // Kök tabanı zeminin yosun yeşiliyle birebir kaynaşır, üst uçlar soluk nane yerine doğal zengin Alp yeşiline açılır
        vec3 tinted_blade = mix(terrain_col * 1.05, base_col * mix(vec3(0.86, 0.94, 0.84), vec3(1.06, 1.08, 0.92), smoothstep(0.24, 0.85, macro_g)), mix(0.72, 0.40, fol_soft));
        grounded_col = mix(terrain_col * 0.94, tinted_blade, smoothstep(0.0, 0.52, root_h));
        root_ao = mix(0.72, mix(1.0, 0.82, fol_soft), smoothstep(0.0, 0.48, root_h)) * max(v_ao, 0.46);
    } else if (is_solid_prop_f && !in_underwater_flora) {
        // Kaya ve devrik kütüklerde zemine temas eden alt kenarda yumuşak toprak/yosun gölgesi (havada/yapıştırılmış hissi biter)
        float prop_h = clamp(v_local_vox.y / 3.5, 0.0, 1.0);
        float contact_ao = mix(0.64, 1.0, smoothstep(0.0, 1.0, prop_h));
        grounded_col = mix(grounded_col * vec3(0.82, 0.82, 0.76), grounded_col, smoothstep(0.0, 0.85, prop_h));
        root_ao = max(v_ao, 0.42) * contact_ao;
    }

    // Dinamik hava karı + yüksek Alp dağ yamacı kar örtüsü (126 m üstünde ladin dallarının üstü karla kaplanır!)
    float dyn_wet = 0.0;
    float snow_mask = 0.0;
    if (v_world_pos.y > 64.12 && !in_underwater_flora && v_uv_kind.z >= -0.5) {
        float alt_snow = smoothstep(126.0, 148.0, v_world_pos.y);
        float eff_snow = max(scene.weather_params.w, alt_snow);
        if (eff_snow > 0.01) {
            float sn_n = noise2(v_world_pos.xz * 0.45) * 0.6 + noise2(v_world_pos.xz * 1.8) * 0.4;
            // Yalnızca yaprak/dal yüzeyleri (gövde kabuğu temiz koyu kahverengi kalır)
            float foliage_gate = is_atomic_tree_f ? smoothstep(0.10, 0.35, v_translucency) : 1.0;
            // Uzak LOD'larda (yatay bakışta yan yüzler baskındır) karlı dağ ağaçları yeşil kalmasın:
            // yakında üst yüzler karlı + alt yüzler koyu yeşil, uzakta ise tüm yaprak konisi karlı görünür.
            float far_snow_wrap = is_atomic_tree_f ? (smoothstep(45.0, 165.0, dist) * alt_snow * 0.78) : 0.0;
            float side_frost = alt_snow * 0.28 * smoothstep(0.42, 0.80, sn_n);
            float face_snow = max(smoothstep(0.08, 0.48, n.y), max(side_frost, far_snow_wrap));
            float patch_snow = mix(
                smoothstep(1.0 - eff_snow * 1.15, 1.10 - eff_snow * 0.85, sn_n),
                1.0,
                far_snow_wrap
            );
            snow_mask = patch_snow
                      * face_snow
                      * mix(smoothstep(0.40, 0.82, v_ao), 1.0, far_snow_wrap)
                      * foliage_gate;
            grounded_col = mix(grounded_col, vec3(0.95, 0.97, 0.995), snow_mask * 0.92);
        }
        dyn_wet = scene.weather_params.z * (1.0 - snow_mask) * smoothstep(0.42, 0.75, v_ao);
        grounded_col *= mix(1.0, 0.72, dyn_wet * 0.75);
    }

    // Yumuşak bitki modu: hafif desatürasyon + kök-uçta açık zeytin/sarı-yeşil gradyan + yumuşak AO tabanı
    if (fol_soft_mask > 0.001) {
        float fol_lum = dot(grounded_col, vec3(0.299, 0.587, 0.114));
        grounded_col = mix(vec3(fol_lum), grounded_col, 1.0 - fol_desat * fol_soft_mask);
        grounded_col = mix(grounded_col, grounded_col * vec3(1.05, 1.025, 0.86) + vec3(0.022, 0.027, 0.010), 0.30 * fol_soft_mask);
        float fol_root_h = is_ground_foliage ? clamp(v_uv_kind.y, 0.0, 1.0) : 0.45;
        float tip_w = fol_soft_mask * smoothstep(0.25, 1.0, fol_root_h);
        grounded_col = mix(grounded_col, grounded_col + vec3(0.026, 0.028, -0.006), 0.42 * tip_w * (is_ground_foliage ? 1.0 : 0.55));
        root_ao = mix(root_ao, max(root_ao, 0.66), fol_soft_mask * 0.75);
    }

    // Lineer albedo dönüşümü + Gece Purkinje tonlaması (voxel_mesh.frag ile %100 uyumlu!)
    vec3 albedo_lin = pow(clamp(grounded_col, 0.0, 1.5), vec3(2.15));
    float luma = dot(albedo_lin, vec3(0.2126, 0.7152, 0.0722));
    vec3 night_col = mix(albedo_lin, vec3(luma) * vec3(0.74, 0.86, 1.15), 0.62);
    vec3 eff_col = mix(night_col, albedo_lin, day_t);

    float lightning = scene.wind_params.w * smoothstep(0.35, 0.75, v_ao);
    vec3 back_col = mix(direct_col, vec3(0.86, 0.96, 1.04) * active_int, 0.42);
    vec3 lit = eff_col * (hemi_amb * root_ao + direct_col * (ndotl * 0.95) * vis + back_col * back_lit * max(vis, 0.25) + vec3(0.55, 0.72, 1.0) * lightning * (0.35 + 0.65 * max(n.y, 0.15)));
    if (fol_soft_mask > 0.001) {
        // Thin-foliage SSS: ışık ters yönden gelirse üst/uç kısımlara yumuşak sarı-yeşil katkı
        vec3 fol_sss = mix(eff_col, vec3(0.78, 0.86, 0.38), 0.60)
            * direct_col * (fol_soft_mask * fol_trans * back_lit * fol_tip_mask * max(vis, 0.25) * 0.28);
        lit += fol_sss;
    }
    // Fresnel kenar ışığı (rim light) + soğuk kırağılı çimen ve yaprak uçlarında serin Alp güneş parıltısı
    float ndotv_f = max(dot(n, -rd), 0.0);
    float rim = pow(1.0 - ndotv_f, mix(3.0, 2.15, fol_soft_mask)) * smoothstep(-0.2, 0.65, n.y) * root_ao;
    vec3 rim_col = mix(sky_amb * 0.88, mix(sun_col, vec3(0.88, 0.96, 1.06), 0.50) * 0.72, smoothstep(-0.15, 0.75, dot(rd, light_dir)) * max(vis, 0.30));
    lit += eff_col * rim_col * rim * (is_day ? mix(0.48, 0.12, fol_soft_mask) : 0.18);
    if (is_day && !in_underwater_flora) {
        float sun_grazing = 0.45 + 0.55 * smoothstep(-0.15, 0.85, dot(rd, light_dir));
        vec3 alpine_tip_col = mix(vec3(0.92, 0.97, 0.88), vec3(1.04, 0.76, 0.54), sunset_t);
        if (is_ground_foliage) {
            float tip_h = smoothstep(0.45, 1.0, clamp(v_uv_kind.y, 0.0, 1.0));
            float tip_lift = tip_h * (0.24 + 0.76 * vis) * sun_grazing * (1.0 - overcast_f * 0.55);
            lit += eff_col * alpine_tip_col * active_int * (tip_lift * mix(0.14, 0.045, fol_soft_mask));
        } else if (is_atomic_tree_f && v_translucency > 0.20) {
            float canopy_tip = pow(1.0 - ndotv_f, 2.4) * smoothstep(0.10, 0.75, n.y) * vis * sun_grazing * (1.0 - overcast_f * 0.55);
            lit += eff_col * alpine_tip_col * active_int * (canopy_tip * mix(0.18, 0.06, fol_soft_mask));
        }
    }
    if (v_uv_kind.z < -0.5) {
        vec3 half_vm = normalize(light_dir - rd);
        float vm_spec = pow(max(dot(n, half_vm), 0.0), 28.0) * (0.18 + 0.22 * vis);
        lit += direct_col * vm_spec * 0.14;
    }
    if (dyn_wet > 0.01) {
        vec3 half_w = normalize(light_dir - rd);
        float w_sp = pow(max(dot(n, half_w), 0.0), 48.0) * dyn_wet * vis;
        lit += direct_col * w_sp * 0.35;
    }
    if (snow_mask > 0.15) {
        // Karlı dağ ladin dallarında temiz beyaz gölge dolgusu (voxel_mesh.frag kar bloğuyla uyumlu)
        float shadow_m = 1.0 - clamp(ndotl * vis, 0.0, 1.0);
        vec3 snow_fill_f = mix(vec3(0.018, 0.030, 0.060), vec3(0.32, 0.36, 0.42), day_t);
        lit += eff_col * snow_fill_f * (shadow_m * snow_mask * root_ao * 0.22);
    }
    // Dinamik nokta ışıklar (ağaçlar, bitkiler ve yerleştirilen bloklar da aydınlansın!)
    int pl_count = min(int(scene.point_light_meta.x + 0.5), 32);
    if (pl_count > 0) {
        vec3 pl_acc = vec3(0.0);
        for (int li = 0; li < pl_count; ++li) {
            vec4 pr = scene.point_lights_pos_rad[li];
            vec3 to_l = pr.xyz - v_rel_pos;
            float d2 = dot(to_l, to_l);
            float rad = pr.w;
            if (d2 >= rad * rad) {
                continue;
            }
            float d = sqrt(max(d2, 1e-4));
            vec3 ldir = to_l / d;
            // 6-yönlü engel/duvar sızma engellemesi (etrafı kapatılan ışık dışarıdaki bitki/bloklara sızmaz!)
            vec3 from_l = -ldir;
            vec3 dw = from_l * from_l;
            vec4 oa = scene.point_lights_occ_a[li];
            vec4 ob = scene.point_lights_occ_b[li];
            float max_d_dir = dw.x * ((from_l.x >= 0.0) ? oa.x : oa.w)
                            + dw.y * ((from_l.y >= 0.0) ? oa.y : ob.x)
                            + dw.z * ((from_l.z >= 0.0) ? oa.z : ob.y);
            float occ = 1.0 - smoothstep(max_d_dir - 0.10, max_d_dir + 0.35, d);
            if (occ <= 0.002) {
                continue;
            }
            float att_win = clamp(1.0 - d2 / (rad * rad), 0.0, 1.0);
            float att = ((att_win * att_win) / (1.0 + 0.14 * d2)) * occ;
            vec4 ci = scene.point_lights_col_int[li];
            float ndl_raw_pl = dot(n, ldir);
            float ndl = (fol_soft_mask > 0.001)
                ? mix(max(ndl_raw_pl, 0.18), max((ndl_raw_pl + fol_wrap_w) / (1.0 + fol_wrap_w), 0.12), fol_soft_mask)
                : max(ndl_raw_pl, 0.18);
            pl_acc += eff_col * ci.rgb * (ci.w * att * ndl);
        }
        lit += pl_acc;
    }
    if (in_underwater_flora) {
        float t_uw = scene.cam_pos_time.w;
        float water_ref_y = (scene.cam_pos_time.y > 64.5 && cam_in_water) ? (scene.cam_pos_time.y + 1.5) : 64.0;
        float depth_under = max(water_ref_y - v_world_pos.y, 0.25);
        float uw_d = clamp(depth_under / 28.0, 0.0, 1.0);

        // Güneş yönüyle hizalı çift-katmanlı animasyonlu su altı kostikleri (deniz tabanı ile uyumlu)
        vec2 cp = v_world_pos.xz + light_dir.xz * (depth_under / max(light_dir.y, 0.22));
        float vor1 = flora_caustic_voronoi(cp * 0.48 + vec2(t_uw * 0.14, -t_uw * 0.09), t_uw);
        vec2 cp2 = vec2(cp.x * 0.80 - cp.y * 0.60, cp.x * 0.60 + cp.y * 0.80);
        float w1 = sin(cp2.x * 2.1 + t_uw * 1.7 + sin(cp2.y * 1.6 - t_uw * 1.2));
        float w2 = cos(cp2.y * 2.3 - t_uw * 1.5 + cos(cp2.x * 1.7 + t_uw * 1.4));
        float w3 = sin((cp2.x - cp2.y) * 2.9 + t_uw * 2.0);
        float c_r = pow(clamp((w1 * w2) * 0.5 + 0.5, 0.0, 1.0), 3.4);
        float c_g = pow(clamp((w2 * w3) * 0.5 + 0.5, 0.0, 1.0), 3.8);
        float c_b = pow(clamp((w3 * w1) * 0.5 + 0.5, 0.0, 1.0), 4.1);
        vec3 caustic_pattern = vec3(
            vor1 * 0.65 + c_r * 0.55,
            vor1 * 0.72 + c_g * 0.60,
            vor1 * 0.78 + c_b * 0.58 + c_g * 0.14
        );

        float sun_elev = smoothstep(0.02, 0.24, light_dir.y);
        float leaf_catch = clamp(n.y * 0.45 + 0.55 + back_lit * 0.65, 0.25, 1.0);
        float depth_att = exp(-depth_under * 0.042);
        vec3 light_col = is_day ? sun_col : moon_col;
        lit += eff_col * light_col * caustic_pattern * vis * active_int * sun_elev * leaf_catch * depth_att * 0.95;

        // Beer-Lambert su altı renk soğurması (sığ mercanlar canlı, derin yosunlar zümrüt-turkuaz)
        vec3 absorb = exp(-depth_under * vec3(0.028, 0.008, 0.009));
        lit *= mix(vec3(1.0), absorb, 0.55);
        lit = mix(lit, lit * vec3(0.46, 0.88, 0.84), uw_d * 0.42);
    }
    // Kamera su altındayken flora/mercan/balıklar için de araziyle birebir aynı su altı sisi!
    float uw_sub_f = cam_in_water ? 1.0 : 0.0;
    if (uw_sub_f > 0.001) {
        float cam_d_f = clamp(max(-scene.planet_seed_params.w - 1.0, 0.0) / 36.0, 0.0, 1.0);
        vec3 shallow_fog_f = mix(vec3(0.004, 0.018, 0.026), vec3(0.024, 0.185, 0.172), day_t);
        vec3 deep_fog_f = mix(vec3(0.002, 0.008, 0.018), vec3(0.007, 0.068, 0.098), day_t);
        vec3 uw_col_f = mix(shallow_fog_f, deep_fog_f, cam_d_f);
        float uw_sun_f = pow(max(dot(rd, light_dir), 0.0), 3.6) * (is_day ? 1.0 : 0.18);
        uw_col_f += vec3(0.04, 0.22, 0.20) * uw_sun_f * (1.0 - cam_d_f * 0.60) * 0.55;
        vec3 tr_uw_f = exp(-dist * vec3(0.032, 0.010, 0.011));
        lit = lit * tr_uw_f + uw_col_f * (vec3(1.0) - tr_uw_f);
    }
    if (v_uv_kind.z < -3.5 && v_uv_kind.z > -4.5) {
        // Ateşböceği: yalnızca gece/alacakaranlıkta ve parlak karın kısmında HDR emisyon (koyu kafa parlamaz)
        float night_boost = smoothstep(0.55, 0.12, day_t) * 1.45;
        float belly_mask = smoothstep(0.28, 0.58, dot(v_color, vec3(0.333)));
        vec3 firefly_glow = mix(vec3(0.68, 1.00, 0.22), vec3(1.00, 0.92, 0.36), v_ao);
        lit = mix(lit, firefly_glow * (0.35 + 2.4 * v_ao) * night_boost, belly_mask * smoothstep(0.02, 0.25, night_boost));
    }

    // 4-Katmanlı Sıcak Atmosferik Derinlik Sisi (voxel_mesh.frag yükseklik integrali ve renkleriyle %100 birebir -> 0 gri hayalet ağaç!)
    float time = scene.cam_pos_time.w;
    float base_sigma = scene.fog_color_density.w;
    float twilight_mist = smoothstep(-0.14, 0.06, sun_dir.y) * (1.0 - smoothstep(0.16, 0.48, sun_dir.y));
    float mist_boost = 1.25 + twilight_mist * 0.85 + scene.weather_params.x * 0.75 + scene.weather_params.y * 0.85;
    vec2 mist_drift = vec2(time * 0.026, -time * 0.016);
    float mist_wisp = 0.62
        + 0.44 * noise2(v_world_pos.xz * 0.0075 + mist_drift)
        + 0.28 * noise2(v_world_pos.xz * 0.022 - mist_drift * 1.5);
    float cam_h_f = max(scene.cam_pos_time.y - 64.0, 0.0);
    float dy_f = v_world_pos.y - scene.cam_pos_time.y;

    float fog_start_f = mix(40.0, 24.0, clamp((base_sigma - 0.0003) / 0.0012, 0.0, 1.0));
    float fog_dist_f = max(dist - fog_start_f, 0.0);
    const float H_FALLOFF_F = 0.0042;
    float b_dy_f = H_FALLOFF_F * dy_f;
    float h_int_f = (abs(b_dy_f) > 0.001) ? (1.0 - exp(-b_dy_f)) / b_dy_f : (1.0 - 0.5 * b_dy_f);
    float valley_opt_f = fog_dist_f * (base_sigma * 0.92) * exp(-H_FALLOFF_F * cam_h_f) * clamp(h_int_f, 0.0, 2.4);

    float user_fog_scale = clamp(base_sigma / 0.00055, 0.0, 4.0);
    float strato_thin_f = exp(-max(scene.cam_pos_time.y - 1400.0, 0.0) / 7500.0);

    float mid_haze_opt_f = 0.0;
    if (dist > 35.0) {
        const float MID_H_FALLOFF_F = 0.0105;
        float mid_b_dy_f = MID_H_FALLOFF_F * dy_f;
        float mid_int_f = (abs(mid_b_dy_f) > 0.001) ? (1.0 - exp(-mid_b_dy_f)) / mid_b_dy_f : (1.0 - 0.5 * mid_b_dy_f);
        float mid_ramp_f = smoothstep(35.0, 72.0, dist);
        float mid_sigma_f = 0.00115 * clamp(user_fog_scale, 0.45, 2.8)
                          * (1.0 + twilight_mist * 0.45 + overcast_f * 0.35);
        mid_haze_opt_f = (dist - 35.0) * mid_ramp_f * mid_sigma_f
                       * exp(-MID_H_FALLOFF_F * cam_h_f) * clamp(mid_int_f, 0.0, 2.2) * strato_thin_f;
    }

    float mist_opt_f = 0.0;
    if (dist > 45.0) {
        const float MIST_H_FALLOFF_F = 0.0240;
        float mb_dy = MIST_H_FALLOFF_F * dy_f;
        float m_int = (abs(mb_dy) > 0.001) ? (1.0 - exp(-mb_dy)) / mb_dy : (1.0 - 0.5 * mb_dy);
        float gh_sigma = 0.00042 * user_fog_scale * mist_boost * mist_wisp * exp(-cam_h_f * 0.0038);
        mist_opt_f = (dist - 45.0) * gh_sigma * exp(-MIST_H_FALLOFF_F * cam_h_f) * clamp(m_int, 0.0, 1.85);
    }
    float aerial_opt_f = max(dist - 110.0, 0.0) * (base_sigma * 0.82) * strato_thin_f;
    float total_opt_f = valley_opt_f + mid_haze_opt_f + mist_opt_f + aerial_opt_f;
    float fog_f = (base_sigma <= 0.000005) ? 0.0 : (1.0 - exp(-total_opt_f));
    float mid_ratio_f = clamp((mid_haze_opt_f + valley_opt_f * 0.5) / max(total_opt_f, 0.0001), 0.0, 1.0);
    float valley_ratio_f = clamp((valley_opt_f + mist_opt_f) / max(total_opt_f, 0.0001), 0.0, 1.0);

    float sdot_raw = dot(rd, sun_dir);
    const float g_mie = 0.76;
    float hg_mie = (1.0 - g_mie * g_mie) / (4.0 * 3.14159265 * pow(max(1.0 + g_mie * g_mie - 2.0 * g_mie * sdot_raw, 0.01), 1.5));
    float sun_scatter = clamp(pow(max(dot(rd, light_dir), 0.0), 3.0) * 0.62 + hg_mie * 0.22, 0.0, 1.0) * mix(0.42, 1.0, vis);
    vec3 alpine_far_f = mix(vec3(0.008, 0.016, 0.040), vec3(0.44, 0.58, 0.76), day_t);
    vec3 cool_haze_day_f = mix(vec3(0.54, 0.65, 0.78), vec3(0.78, 0.82, 0.90), (0.28 + 0.45 * twilight_mist) * smoothstep(-0.30, 0.85, sdot_raw));
    vec3 cool_haze_col_f = mix(vec3(0.010, 0.018, 0.042), cool_haze_day_f, day_t);
    vec3 mist_sun_tint = mix(vec3(0.66, 0.76, 0.88), vec3(0.88, 0.86, 0.90), (0.32 + 0.52 * twilight_mist) * smoothstep(-0.25, 0.85, sdot_raw));
    vec3 valley_mist_col = mix(vec3(0.010, 0.020, 0.046), mist_sun_tint, day_t);
    vec3 far_base_f = mix(scene.fog_color_density.xyz, alpine_far_f, 0.50);
    vec3 fog_base = mix(far_base_f, cool_haze_col_f, mid_ratio_f * 0.68);
    fog_base = mix(fog_base, valley_mist_col, valley_ratio_f * (0.44 + 0.26 * twilight_mist));
    if (overcast_f > 0.01) {
        vec3 storm_fog_f = mix(vec3(0.022, 0.028, 0.042), vec3(0.28, 0.30, 0.34), day_t);
        fog_base = mix(fog_base, storm_fog_f, overcast_f * 0.55);
    }
    vec3 scatter_col = is_day ? mix(vec3(1.06, 0.90, 0.66), vec3(1.08, 0.58, 0.28), sunset_t) : vec3(0.14, 0.22, 0.44);
    vec3 fog_col = mix(fog_base, scatter_col, sun_scatter * (is_day ? 0.58 : 0.14) * (1.0 - overcast_f * 0.45));
    vec3 col = mix(lit, fog_col, clamp(fog_f * (1.0 - uw_sub_f), 0.0, 0.72));

    // Kırılacak gerçek ağaç voksellerinin yüzeyi üzerinde İŞARET-İÇİ ŞEFFAF, yalnızca ince kenar çizgisi!
    if (is_atomic_tree_f && scene.brush_sphere.w > 2.75 && scene.brush_sphere.w < 4.5) {
        float r = max(scene.point_light_meta.y, 0.16);
        vec3 ln = normalize(v_local_norm);
        vec3 cell_idx = floor(v_local_vox.xyz - ln * 0.25);
        float tree_vox_f = (v_local_vox.w > 2.5) ? 0.625 : ((v_local_vox.w > 1.5) ? 0.1875 : 0.0625);
        vec3 cell_center_rel = v_rel_pos + ((cell_idx + 0.5) - v_local_vox.xyz) * tree_vox_f;
        vec3 dv = cell_center_rel - scene.brush_sphere.xyz;
        if (dot(dv, dv) <= r * r) {
            vec3 fv = fract(v_local_vox.xyz);
            vec3 ed = min(fv, 1.0 - fv);
            float min_e = (abs(ln.y) > 0.5) ? min(ed.x, ed.z) : ((abs(ln.x) > 0.5) ? min(ed.y, ed.z) : min(ed.x, ed.y));
            float vox_wire = 1.0 - smoothstep(0.02, 0.075, min_e);
            if (vox_wire > 0.01) {
                col = mix(col, vec3(1.0, 0.64, 0.26), vox_wire * 0.72 * 0.85);
            }
        }
    }

    // Hedeflenen canlı / ağaç / kütük / cisim için YALNIZCA ince dış hat (nesnenin iç rengi hiç değişmez!)
    if (scene.brush_sphere.w > 4.5 && v_uv_kind.z > -5.5) {
        float bm = scene.brush_sphere.w;
        bool kind_ok = (bm < 4.5)
            ? (v_uv_kind.z > 5.5 && v_uv_kind.z < 6.5)
            : ((bm < 5.5)
                ? (v_uv_kind.z < -1.2 && v_uv_kind.z > -1.8)
                : ((v_uv_kind.z > 3.5 && v_uv_kind.z < 5.5) || (v_uv_kind.z > -0.5 && v_uv_kind.z < 0.5)));
        if (kind_ok) {
            vec3 d_ent = abs(v_rel_pos - scene.brush_sphere.xyz);
            vec3 he_ent = max(scene.point_light_meta.yzw, vec3(0.18));
            if (d_ent.x <= he_ent.x && d_ent.y <= he_ent.y && d_ent.z <= he_ent.z) {
                // Yalnızca gerçek 1-2 px silüet/kenar geçişleri (iç yüzeylerin rengi %100 korunur!)
                float ndotv_hl = max(dot(n, -rd), 0.0);
                float n_edge = smoothstep(0.18, 0.55, length(fwidth(n)));
                float grazing_edge = smoothstep(0.84, 0.97, 1.0 - ndotv_hl);
                float edge_line = max(n_edge * 0.85, grazing_edge * 0.70);
                if (edge_line > 0.02) {
                    vec3 hl_col = vec3(1.12, 1.04, 0.72);
                    float pv2 = 0.04 + 0.96 * pow(max(0.0, cos(6.2831853 * scene.cam_pos_time.w / 1.5)), 8.0);
                    col = mix(col, hl_col, clamp(edge_line, 0.0, 0.88) * pv2);
                }
            }
        }
    }

    out_color = vec4(max(col, vec3(0.0)), 1.0);
}
