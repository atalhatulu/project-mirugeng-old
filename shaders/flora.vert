#version 460

// Per-vertex (binding = 0)
layout(location = 0) in vec4 in_pos_wind;   // xyz: yerel konum, w: rüzgar katsayısı (0..1)
layout(location = 1) in vec4 in_norm_ao;    // xyz: normal, w: AO
layout(location = 2) in vec4 in_color_tint; // rgb: taban renk, a: tint maskesi (0=gövde, 1=yaprak/çiçek)

// Per-instance (binding = 1)
layout(location = 3) in vec4 inst_pos_scale; // xyz: anchor'a göre konum (m), w: ölçek
layout(location = 4) in vec4 inst_rot_color; // x: yaw (rad), yzw: renk tonu çarpanı

layout(std140, set = 0, binding = 0) uniform SceneUBO {
    mat4 view_proj;
    mat4 inv_view_proj;
    mat4 light_vp[2];
    vec4 cam_pos_time;      // xyz: cam_pos, w: time
    vec4 sun_dir_intensity; // xyz: sun_dir, w: intensity
    vec4 fog_color_density; // xyz: horizon fog rgb, w: fog density
    vec4 screen_hud_params; // x: w, y: h, z: hud, w: wireframe
    vec4 shadow_params;     // x: c0_dist, y: c1_dist, z: shadow_on, w: 1/res
    vec4 planet_seed_params;
    vec4 brush_sphere;
    vec4 weather_params;    // x: rain, y: snow, z: wetness, w: snow_cover
    vec4 wind_params;       // x: wind_x, y: wind_z, z: precip_time, w: lightning_flash
} scene;

layout(push_constant) uniform FloraPush {
    vec4 anchor_fade; // xyz: (flora_anchor - cam_pos), w: max_fade_dist (m)
    uvec4 cascade_pad;
} pc;

layout(location = 0) out vec3 v_rel_pos;
layout(location = 1) out vec3 v_world_pos;
layout(location = 2) out vec3 v_normal;
layout(location = 3) out vec3 v_color;
layout(location = 4) out float v_ao;
layout(location = 5) out float v_translucency;
layout(location = 6) out vec3 v_uv_kind;

float hash_inst(uint id) {
    uint h = id * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    h = (h >> 22u) ^ h;
    return float(h & 0xFFFFFFu) / 16777216.0;
}

void main() {
    // 0-50m tam yoğunluk, 50-160m instance_id tabanlı deterministik seyreltme, 160m+ arazi shader'ına devir
    // Kuşlar (tag -2.0) için 280m'ye kadar uzatılmış görünürlük!
    float tag = in_norm_ao.w;
    bool is_creature = (tag < 0.0);
    bool is_bird = (tag < -1.5 && tag >= -2.5);
    bool is_fish = (tag < -2.5 && tag >= -3.5);
    bool is_firefly = (tag < -3.5);

    vec3 base_rel = pc.anchor_fade.xyz + inst_pos_scale.xyz;
    float dist = length(base_rel);
    float max_d = (pc.anchor_fade.w > 1.0) ? pc.anchor_fade.w : (is_bird ? 280.0 : 160.0);
    if (dist >= max_d) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }
    float fade_start = is_bird ? 140.0 : min(50.0, max_d * 0.45);
    float density_falloff = 1.0 - smoothstep(fade_start, max_d, dist);
    if (dist > fade_start && hash_inst(uint(gl_InstanceIndex)) > density_falloff) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }

    float inst_rnd = hash_inst(uint(gl_InstanceIndex) ^ 0x9E37u);
    float eff_scale = inst_pos_scale.w;
    vec3 local = in_pos_wind.xyz * eff_scale;

    vec3 world_base = scene.cam_pos_time.xyz + base_rel;
    float time = scene.cam_pos_time.w;

    float glide_ang = time * (0.32 + 0.16 * inst_rnd) + inst_rnd * 6.28318;
    float swim_ang = time * (0.65 + 0.35 * inst_rnd) + inst_rnd * 6.28318;
    float yaw = is_bird ? glide_ang : (is_fish ? swim_ang : inst_rot_color.x);
    float cy = cos(yaw);
    float sy = sin(yaw);

    // Balık yüzme dalgası ve kuş/kelebek omuz menteşeli kanat dönüşü (yerel uzayda, dönüşten önce -> kanat kopmaz!)
    vec3 n_loc = in_norm_ao.xyz;
    if (is_fish) {
        float swim_wave = sin(time * (8.0 + 3.0 * inst_rnd) + inst_rnd * 21.0 - local.z * 3.2);
        local.x += swim_wave * abs(in_pos_wind.w) * 0.24 * eff_scale;
    } else if (is_bird && in_pos_wind.w > 0.5) {
        float sgn = (in_pos_wind.x >= 0.0) ? 1.0 : -1.0;
        float pivot_x = sgn * 0.09 * eff_scale;
        float pivot_y = 0.095 * eff_scale;
        float flap_ang = sin(time * (6.8 + 1.8 * inst_rnd) + inst_rnd * 19.0) * 0.58;
        float ca = cos(flap_ang);
        float sa = sin(flap_ang);
        float dx = (local.x - pivot_x) * sgn;
        float dy = local.y - pivot_y;
        local.x = pivot_x + (dx * ca - dy * sa) * sgn;
        local.y = pivot_y + (dx * sa + dy * ca);
        float nx_s = n_loc.x * sgn;
        n_loc.x = (nx_s * ca - n_loc.y * sa) * sgn;
        n_loc.y = nx_s * sa + n_loc.y * ca;
    } else if (is_creature && !is_bird && !is_fish && !is_firefly && in_pos_wind.w > 0.5) {
        float sgn = (in_pos_wind.x >= 0.0) ? 1.0 : -1.0;
        float pivot_x = sgn * 0.03 * eff_scale;
        float pivot_y = 0.055 * eff_scale;
        float flap_ang = sin(time * 22.0 + inst_rnd * 25.0) * 0.72;
        float ca = cos(flap_ang);
        float sa = sin(flap_ang);
        float dx = (local.x - pivot_x) * sgn;
        float dy = local.y - pivot_y;
        local.x = pivot_x + (dx * ca - dy * sa) * sgn;
        local.y = pivot_y + (dx * sa + dy * ca);
        float nx_s = n_loc.x * sgn;
        n_loc.x = (nx_s * ca - n_loc.y * sa) * sgn;
        n_loc.y = nx_s * sa + n_loc.y * ca;
    }

    vec3 rot_p = vec3(local.x * cy - local.z * sy, local.y, local.x * sy + local.z * cy);
    vec3 rot_n = normalize(vec3(n_loc.x * cy - n_loc.z * sy, n_loc.y, n_loc.x * sy + n_loc.z * cy));

    float firefly_pulse = 0.95;
    if (is_bird) {
        // Kuş: gökyüzünde dairesel süzülme (kanat çırpma yukarıda omuz menteşesinden uygulandı)
        float glide_rad = 4.5 + 3.5 * inst_rnd;
        base_rel.x += cos(glide_ang) * glide_rad;
        base_rel.z += sin(glide_ang) * glide_rad;
        base_rel.y += sin(time * 1.15 + inst_rnd * 13.0) * 1.4;
    } else if (is_fish) {
        // Balık: su altında dairesel yüzme yörüngesi
        float swim_rad = 1.2 + 0.9 * inst_rnd;
        base_rel.x += cos(swim_ang) * swim_rad;
        base_rel.z += sin(swim_ang) * swim_rad;
        base_rel.y += sin(time * 1.55 + inst_rnd * 17.0) * 0.16;
    } else if (is_firefly) {
        // Ateşböceği: yumuşak süzülme + nabızlı parıltı fazı
        base_rel.x += sin(time * 0.92 + inst_rnd * 31.0) * 0.85;
        base_rel.z += cos(time * 0.84 + inst_rnd * 27.0) * 0.85;
        base_rel.y += sin(time * 1.70 + inst_rnd * 19.0) * 0.42;
        firefly_pulse = pow(0.5 + 0.5 * sin(time * (2.6 + 2.2 * inst_rnd) + inst_rnd * 43.0), 1.6);
    } else if (is_creature) {
        // Kelebek/böcek (tag -1.0): çiçek çevresinde süzülme
        base_rel.x += sin(time * 1.25 + inst_rnd * 19.0) * 0.75;
        base_rel.z += cos(time * 1.05 + inst_rnd * 23.0) * 0.75;
        base_rel.y += sin(time * 2.30 + inst_rnd * 11.0) * 0.24;
    } else {
        float bend_w = pow(clamp(in_pos_wind.w, 0.0, 1.0), 1.5);
        if (world_base.y < 63.6) {
            // Su altı (SPECIES_KELP): yavaş su altı akıntısı salınımı
            float cur_x = sin(world_base.x * 0.28 + world_base.z * 0.19 + time * 1.15 + inst_rnd * 6.28318);
            float cur_z = cos(world_base.x * 0.21 - world_base.z * 0.31 + time * 0.92 + inst_rnd * 4.71239);
            float sw = bend_w * eff_scale * 0.14;
            rot_p.x += cur_x * sw;
            rot_p.z += cur_z * sw;
        } else {
            // Karasal bitki örtüsü: scene.wind_params.xy rüzgar yön ve şiddeti
            vec2 wind_v = scene.wind_params.xy;
            float wind_spd = length(wind_v);
            vec2 wind_dir = (wind_spd > 0.05) ? (wind_v / wind_spd) : vec2(0.92, 0.39);
            float wind_scale = clamp(0.65 + wind_spd * 0.24, 0.65, 2.60);
            float w_proj = dot(world_base.xz, wind_dir);
            float w_perp = dot(world_base.xz, vec2(-wind_dir.y, wind_dir.x));
            float gust = sin(w_proj * 0.14 + w_perp * 0.06 - time * (1.5 + wind_spd * 0.22)) * 0.65
                       + cos(w_proj * 0.29 - w_perp * 0.17 - time * (2.6 + wind_spd * 0.28)) * 0.35;
            float flutter = sin(world_base.x * 1.85 + world_base.z * 2.15 + time * (5.6 + wind_spd * 0.45) + inst_rnd * 6.28318) * 0.26;
            float w_amp = bend_w * eff_scale * 0.15 * wind_scale;
            float lean = clamp(wind_spd * 0.055, 0.0, 0.35) * bend_w * eff_scale;
            rot_p.x += wind_dir.x * (lean + gust * w_amp) + flutter * w_amp;
            rot_p.z += wind_dir.y * (lean + gust * w_amp) - flutter * 0.6 * w_amp;
        }
    }

    vec3 rel_pos = base_rel + rot_p;
    vec3 world_pos = scene.cam_pos_time.xyz + rel_pos;

    v_rel_pos = rel_pos;
    v_world_pos = world_pos;
    v_normal = rot_n;
    vec3 inst_hue = inst_rot_color.yzw * (0.90 + 0.20 * inst_rnd);
    vec3 base_tint_rgb = in_color_tint.rgb;
    if (in_color_tint.a > 2.5 && inst_rot_color.w < 0.75) {
        // Kahverengi mantar varyantı: kırmızı şapka yerine sıcak krem taban üzerinden tonlanır
        base_tint_rgb = vec3(0.92, 0.86, 0.78);
    }
    v_color = base_tint_rgb * mix(vec3(1.0), inst_hue, clamp(in_color_tint.a, 0.0, 1.0));
    v_ao = is_firefly ? firefly_pulse : (is_creature ? 0.95 : in_norm_ao.w);
    v_translucency = min(in_color_tint.a, 1.0);
    float kind = is_firefly ? -4.0 : (is_fish ? -3.0 : (is_bird ? -2.0 : (is_creature ? -1.0 : ((in_color_tint.a > 1.5) ? 2.0 : ((in_color_tint.a > 0.75) ? 1.0 : 0.0)))));
    v_uv_kind = vec3(clamp((in_pos_wind.x + 0.25) * 2.0, 0.0, 0.999), clamp(in_pos_wind.y * 2.0, 0.0, 0.999), kind);

    gl_Position = scene.view_proj * vec4(rel_pos, 1.0);
}
