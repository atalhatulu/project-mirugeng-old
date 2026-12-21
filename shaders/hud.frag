#version 460

layout(location = 0) in vec2 v_uv;

layout(std140, set = 0, binding = 0) uniform SceneUBO {
    mat4 view_proj;
    mat4 inv_view_proj;
    mat4 light_vp[2];
    vec4 cam_pos_time;
    vec4 sun_dir_intensity;
    vec4 fog_color_density;
    vec4 screen_hud_params; // x: width, y: height, z: hud_enabled, w: wireframe
    vec4 shadow_params;
    vec4 planet_seed_params; // x: seed offset X (m), y: seed offset Z (m)
    vec4 brush_sphere;       // xyz: kamera-göreli küre merkezi (m), w: yarıçap (m)
    vec4 weather_params;     // x: rain, y: snow, z: wetness, w: snow_cover
    vec4 wind_params;        // x: wind_x, y: wind_z, z: precip_time, w: lightning_flash
    vec4 point_light_meta;   // x: light_count, yzw: 3D preview box half_extents (hx, hy, hz)
} scene;

layout(std430, set = 0, binding = 1) readonly buffer HudOverlay {
    uint hud_data[];
};

layout(set = 0, binding = 3) uniform sampler2D depth_tex;

layout(push_constant) uniform OverlayPush {
    vec4 mode_pad; // x: 0.0 = sky pass, 1.0 = hud+crosshair pass
    uvec4 cascade_pad;
} pc;

layout(location = 0) out vec4 out_color;

vec4 decode_gameplay_hud(uint code) {
    if (code == 1u) return vec4(0.06, 0.08, 0.12, 0.44);
    if (code == 2u) return vec4(0.02, 0.03, 0.05, 0.72);
    if (code == 3u) return vec4(0.97, 0.98, 1.00, 1.0);
    if (code == 4u) return vec4(1.00, 0.86, 0.36, 1.0);
    if (code == 5u) return vec4(0.46, 0.92, 0.56, 1.0);
    if (code == 6u) return vec4(0.11, 0.13, 0.17, 0.48);
    if (code == 7u) return vec4(0.22, 0.26, 0.34, 0.64);
    if (code == 8u) return vec4(1.00, 1.00, 1.00, 0.32);
    if (code == 9u) return vec4(0.92, 0.30, 0.28, 1.0);
    if (code == 10u) return vec4(0.08, 0.10, 0.14, 0.52);
    if (code == 11u) return vec4(0.32, 0.82, 0.98, 1.0);
    if (code == 12u) return vec4(0.72, 0.76, 0.84, 0.88);
    if (code == 13u) return vec4(0.05, 0.06, 0.09, 0.68);
    if (code >= 16u && code <= 35u) {
        const vec3 MAP_PAL[20] = vec3[20](
            vec3(0.04, 0.14, 0.34), // 16: Derin okyanus
            vec3(0.09, 0.30, 0.50), // 17: Sığ su
            vec3(0.14, 0.52, 0.58), // 18: Kıyı/resif
            vec3(0.76, 0.86, 0.95), // 19: Deniz buzu
            vec3(0.94, 0.96, 1.00), // 20: Kar
            vec3(0.45, 0.42, 0.34), // 21: Tundra
            vec3(0.14, 0.34, 0.16), // 22: Tayga / koyu ağaç tacı
            vec3(0.30, 0.56, 0.20), // 23: Çayır / ova
            vec3(0.18, 0.46, 0.14), // 24: Orman / canlı ağaç tacı
            vec3(0.58, 0.54, 0.26), // 25: Savan
            vec3(0.84, 0.74, 0.50), // 26: Kum / kumsal
            vec3(0.66, 0.44, 0.28), // 27: Toprak / kanyon
            vec3(0.48, 0.46, 0.44), // 28: Kaya / dağ
            vec3(0.26, 0.36, 0.48), // 29: Kontur / ızgara
            vec3(0.96, 0.24, 0.18), // 30: Kırmızı vurgu
            vec3(0.98, 0.62, 0.16), // 31: Turuncu vurgu
            vec3(0.22, 0.84, 0.96), // 32: Camgöbeği vurgu
            vec3(0.22, 0.26, 0.34), // 33: Koyu taş
            vec3(0.36, 0.44, 0.32), // 34: Yosunlu kaya
            vec3(0.68, 0.30, 0.78)  // 35: Mor vurgu
        );
        return vec4(MAP_PAL[code - 16u], 0.96);
    }
    if (code >= 40u && code <= 52u) {
        const vec3 ICON_PAL[13] = vec3[13](
            vec3(0.68, 0.48, 0.28), // 40: wood plank
            vec3(0.38, 0.24, 0.14), // 41: dark bark
            vec3(0.58, 0.60, 0.64), // 42: stone grey
            vec3(0.38, 0.40, 0.44), // 43: stone dark
            vec3(0.30, 0.72, 0.28), // 44: grass green
            vec3(0.88, 0.78, 0.52), // 45: sand gold
            vec3(0.24, 0.25, 0.30), // 46: basalt dark
            vec3(0.92, 0.96, 1.00), // 47: snow white
            vec3(1.00, 0.56, 0.14), // 48: flame orange
            vec3(1.00, 0.92, 0.38), // 49: flame yellow
            vec3(0.26, 0.94, 0.56), // 50: emerald glow
            vec3(0.32, 0.76, 1.00), // 51: cool crystal
            vec3(0.76, 0.80, 0.86)  // 52: iron/tool steel
        );
        return vec4(ICON_PAL[code - 40u], 1.0);
    }
    return vec4(0.0);
}

// Derinlik örtmesi: hologram ön yüzeyi sahne derinliğinin arkasındaysa (yerin altında/duvar arkasında)
// kırmızı uyarı rengi + yarı saydam X-ray hayalet olarak göster.
float depth_occ(float t_front, float scene_dist) {
    return smoothstep(0.02, 0.08, t_front - scene_dist);
}

float depth_vis(float t_front, float scene_dist) {
    return mix(1.0, 0.44, depth_occ(t_front, scene_dist));
}

vec3 shade_buried(vec3 col, float t_front, float scene_dist, float t_anim) {
    float occ = depth_occ(t_front, scene_dist);
    float warn_pulse = 0.78 + 0.22 * sin(t_anim * 6.5);
    vec3 warn_red = vec3(1.0, 0.16, 0.12) * warn_pulse;
    return mix(col, warn_red, occ * 0.90);
}

// `BUILD_MATERIALS` (`0..=11`) ile birebir eşleşen gerçekçi blok önizleme rengi
vec3 build_mat_color(uint mat_code) {
    if (mat_code == 0u) return vec3(0.56, 0.56, 0.55); // STONE
    if (mat_code == 1u) return vec3(0.50, 0.36, 0.24); // WOOD
    if (mat_code == 2u) return vec3(0.76, 0.42, 0.28); // RED_SANDSTONE
    if (mat_code == 3u) return vec3(0.32, 0.33, 0.36); // BASALT
    if (mat_code == 4u) return vec3(0.42, 0.32, 0.24); // DIRT
    if (mat_code == 5u) return vec3(0.28, 0.54, 0.24); // GRASS
    if (mat_code == 6u) return vec3(0.78, 0.70, 0.50); // SAND
    if (mat_code == 7u) return vec3(0.88, 0.92, 0.98); // SNOW
    if (mat_code == 8u) return vec3(0.52, 0.78, 0.96); // PACKED_ICE
    if (mat_code == 9u) return vec3(1.00, 0.52, 0.16); // CAMPFIRE_EMBER
    if (mat_code == 10u) return vec3(0.88, 0.94, 1.00); // CRYSTAL / MIRROR
    if (mat_code == 11u) return vec3(0.52, 0.90, 0.96); // PRISM
    return vec3(0.24, 0.84, 0.96);
}

// Gerçek 3B voksel raymarcher yardımcı fonksiyonları (elde tutulan alet, blok ve alevli meşale)
uint read_hud_byte(int x, int y) {
    uint idx = uint(y * 512 + x);
    return (hud_data[idx >> 2u] >> ((idx & 3u) * 8u)) & 0xFFu;
}

float hash3_vox(ivec3 p) {
    vec3 q = fract(vec3(p) * vec3(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yxz + 33.33);
    return fract((q.x + q.y) * q.z);
}

mat2 rot2d(float a) {
    float s = sin(a), c = cos(a);
    return mat2(c, -s, s, c);
}

// 12x12x12 yerel voksel uzayında eşya geometrisi ve malzemesi:
// out.rgb = albedo/emissive renk, out.a = 0 (boş), 1 (mat voksel), 2 (emissive ateş/kristal), 3 (parlak ayna/buz)
vec4 sample_held_voxel(ivec3 p, uint item_id, float t) {
    if (any(lessThan(p, ivec3(0))) || any(greaterThanEqual(p, ivec3(12)))) {
        return vec4(0.0);
    }
    float n = hash3_vox(p);

    // 10: Mirugeng Ortaçağ Demir-Kafesli Meşale (ahşap direk + demir bilezik + 4x4 demir çanak + 4 köşe kafes + 3B alev)
    if (item_id == 10u) {
        // Sağlam 2x2 ahşap sap (y = 0..5) + ortada demir bilezik (y = 3)
        if (p.x >= 5 && p.x <= 6 && p.z >= 5 && p.z <= 6 && p.y >= 0 && p.y <= 5) {
            if (p.y == 3) {
                return vec4(mix(vec3(0.24, 0.25, 0.29), vec3(0.16, 0.17, 0.20), n), 1.0);
            }
            vec3 wood = mix(vec3(0.46, 0.30, 0.16), vec3(0.32, 0.20, 0.11), n * 0.8 + float((p.y + p.x) & 1) * 0.2);
            return vec4(wood, 1.0);
        }
        // Genişleyen 4x2x4 koyu demir ateş çanağı (y = 6..7)
        if (p.x >= 4 && p.x <= 7 && p.z >= 4 && p.z <= 7 && p.y >= 6 && p.y <= 7) {
            vec3 iron = mix(vec3(0.22, 0.23, 0.27), vec3(0.14, 0.15, 0.18), n * 0.85);
            return vec4(iron, 1.0);
        }
        // 4 dış köşede ince demir kafes direkleri (y = 8..9)
        if ((p.y == 8 || p.y == 9) && (p.x == 4 || p.x == 7) && (p.z == 4 || p.z == 7)) {
            return vec4(mix(vec3(0.24, 0.25, 0.30), vec3(0.15, 0.16, 0.20), n), 1.0);
        }
        // Çanağın içinden yükselen dolgun 3B hareket eden ateş dili (y = 8..11)
        if (p.y >= 8 && p.y <= 11) {
            float sway_x = sin(t * 11.5 + float(p.y) * 1.35) * 0.55;
            float sway_z = cos(t * 9.3 + float(p.y) * 1.15) * 0.45;
            vec2 fc = vec2(5.5 + sway_x, 5.5 + sway_z);
            float d = length(vec2(float(p.x), float(p.z)) - fc);
            if (p.y == 8 && p.x >= 5 && p.x <= 6 && p.z >= 5 && p.z <= 6) {
                return vec4(vec3(1.0, 0.88, 0.34) * 1.25, 2.0);
            }
            if (p.y == 9 && d < 1.35) {
                vec3 col = mix(vec3(1.0, 0.86, 0.30), vec3(1.0, 0.44, 0.06), clamp(d * 0.72, 0.0, 1.0));
                return vec4(col * 1.30, 2.0);
            }
            if (p.y == 10 && d < 1.05) {
                vec3 col = mix(vec3(1.0, 0.68, 0.14), vec3(0.96, 0.26, 0.03), clamp(d, 0.0, 1.0));
                return vec4(col * 1.22, 2.0);
            }
            float spark_phase = fract(t * 1.8);
            if (p.y == 11 && spark_phase < 0.70 && d < 0.72) {
                return vec4(vec3(1.0, 0.56, 0.10) * 1.18, 2.0);
            }
        }
        return vec4(0.0);
    }

    // 13 (Taş Balta) & 16 (Ahşap Balta): 3B sap + 3B kabartmalı balta başı
    if (item_id == 13u || item_id == 16u) {
        bool is_wood = (item_id == 16u);
        vec3 head_c = is_wood ? vec3(0.56, 0.39, 0.22) : vec3(0.56, 0.58, 0.62);
        vec3 edge_c = is_wood ? vec3(0.70, 0.50, 0.28) : vec3(0.78, 0.81, 0.86);
        // Diyagonal ahşap sap (2 voksel derinlik)
        if (p.z >= 5 && p.z <= 6 && p.y >= 1 && p.y <= 9 && abs(p.x - p.y) <= 0) {
            return vec4(mix(vec3(0.45, 0.29, 0.15), vec3(0.32, 0.20, 0.11), n), 1.0);
        }
        if (p.z >= 5 && p.z <= 6 && p.y >= 2 && p.y <= 8 && p.x == p.y + 1) {
            return vec4(mix(vec3(0.38, 0.24, 0.13), vec3(0.28, 0.17, 0.09), n), 1.0);
        }
        // 3B Balta başı (sol-üstte geniş ve pahlı)
        if (p.z >= 4 && p.z <= 7 && p.y >= 6 && p.y <= 10 && p.x >= 4 && p.x <= 8) {
            bool thick_core = (p.x >= 6 && p.y >= 7 && p.y <= 9);
            bool blade = (p.z >= 5 && p.z <= 6 && p.x >= 4 && p.x <= 7 && p.y >= 6 && p.y <= 10);
            if (thick_core || blade) {
                bool is_edge = (p.x == 4 || p.y == 10);
                return vec4(mix(is_edge ? edge_c : head_c, head_c * 0.82, n * 0.35), 1.0);
            }
        }
        return vec4(0.0);
    }

    // 14 (Taş Kazma) & 17 (Ahşap Kazma): 3B sap + kavisli çift uçlu 3B kazma başı
    if (item_id == 14u || item_id == 17u) {
        bool is_wood = (item_id == 17u);
        vec3 head_c = is_wood ? vec3(0.56, 0.39, 0.22) : vec3(0.56, 0.58, 0.62);
        vec3 edge_c = is_wood ? vec3(0.72, 0.52, 0.28) : vec3(0.80, 0.84, 0.88);
        if (p.z >= 5 && p.z <= 6 && p.y >= 1 && p.y <= 8 && abs(p.x - p.y) <= 0) {
            return vec4(mix(vec3(0.45, 0.29, 0.15), vec3(0.31, 0.19, 0.10), n), 1.0);
        }
        if (p.z >= 5 && p.z <= 6 && p.y >= 2 && p.y <= 7 && p.x == p.y + 1) {
            return vec4(mix(vec3(0.36, 0.22, 0.12), vec3(0.26, 0.16, 0.09), n), 1.0);
        }
        // Kavisli baş (y = 7..10)
        bool arc = (p.z >= 5 && p.z <= 6) && (
            (p.y == 10 && p.x >= 4 && p.x <= 8) ||
            (p.y == 9 && p.x >= 3 && p.x <= 9) ||
            (p.y == 8 && (p.x == 2 || p.x == 3 || p.x == 8 || p.x == 9)) ||
            (p.y == 7 && (p.x == 2 || p.x == 9))
        );
        bool collar = (p.z >= 4 && p.z <= 7 && p.x >= 6 && p.x <= 8 && p.y >= 8 && p.y <= 9);
        if (arc || collar) {
            bool is_tip = (p.y <= 8 && (p.x <= 2 || p.x >= 9)) || p.y == 10;
            return vec4(mix(is_tip ? edge_c : head_c, head_c * 0.80, n * 0.32), 1.0);
        }
        return vec4(0.0);
    }

    // 18 (Ahşap Kürek) & 19 (Taş Kürek): 3B ahşap sap + T-kabza + yanları kıvrık geniş 3B kürek kepçesi
    if (item_id == 18u || item_id == 19u) {
        bool is_wood = (item_id == 18u);
        vec3 head_c = is_wood ? vec3(0.56, 0.39, 0.22) : vec3(0.56, 0.58, 0.62);
        vec3 edge_c = is_wood ? vec3(0.72, 0.52, 0.28) : vec3(0.80, 0.84, 0.88);
        // Diyagonal ahşap sap (y = 1..6)
        if (p.z >= 5 && p.z <= 6 && p.y >= 1 && p.y <= 6 && (p.x == p.y || p.x == p.y + 1)) {
            return vec4(mix(vec3(0.45, 0.29, 0.15), vec3(0.31, 0.19, 0.10), n), 1.0);
        }
        // Alt T-kabza
        if (p.z >= 4 && p.z <= 7 && p.y == 1 && p.x >= 0 && p.x <= 2) {
            return vec4(mix(vec3(0.38, 0.24, 0.13), vec3(0.28, 0.17, 0.09), n), 1.0);
        }
        // Geniş 3B kürek kepçesi (y = 6..10, x = 5..10; yan kenarlar 1 voksel öne kıvrık)
        if (p.y >= 6 && p.y <= 10 && p.x >= 5 && p.x <= 10) {
            bool back_plate = (p.z == 5 || p.z == 6) && (
                (p.y >= 6 && p.y <= 9 && p.x >= 6 && p.x <= 9) ||
                (p.y == 10 && p.x >= 7 && p.x <= 9) ||
                (p.x == 10 && p.y >= 7 && p.y <= 9)
            );
            bool rim_lip = (p.z == 7) && (
                (p.y == 6 && p.x >= 6 && p.x <= 9) ||
                (p.x == 6 && p.y >= 6 && p.y <= 9)
            );
            if (back_plate || rim_lip) {
                bool is_tip = (p.y == 10 || p.x == 10);
                return vec4(mix(is_tip ? edge_c : head_c, head_c * 0.82, n * 0.30), 1.0);
            }
        }
        return vec4(0.0);
    }

    // 0: Yıkım / Fizik aracı (3B çelik gövde + parlayan cyan kristal ucu)
    if (item_id == 0u) {
        if (p.z >= 5 && p.z <= 6 && p.y >= 1 && p.y <= 7 && (p.x == p.y || p.x == p.y + 1)) {
            return vec4(mix(vec3(0.44, 0.48, 0.56), vec3(0.30, 0.34, 0.42), n), 1.0);
        }
        if (p.x >= 6 && p.x <= 9 && p.y >= 7 && p.y <= 10 && p.z >= 4 && p.z <= 7) {
            bool core = (p.x >= 7 && p.x <= 8 && p.y >= 8 && p.y <= 9 && p.z >= 5 && p.z <= 6);
            return core ? vec4(vec3(0.35, 0.92, 1.0) * 1.25, 2.0) : vec4(vec3(0.55, 0.62, 0.72), 3.0);
        }
        return vec4(0.0);
    }

    // 15: 3B Orman Meyvesi salkımı + yeşil yaprak
    if (item_id == 15u) {
        vec3 q = vec3(p) - vec3(5.5, 4.8, 5.5);
        if (length(q) < 2.6 || length(q - vec3(1.4, -0.5, 0.8)) < 1.8 || length(q - vec3(-1.3, -0.6, -0.7)) < 1.8) {
            return vec4(mix(vec3(0.84, 0.12, 0.18), vec3(0.62, 0.07, 0.12), n), 1.0);
        }
        if (p.y >= 7 && p.y <= 8 && p.x >= 4 && p.x <= 7 && p.z >= 4 && p.z <= 7) {
            return vec4(mix(vec3(0.20, 0.62, 0.22), vec3(0.14, 0.44, 0.16), n), 1.0);
        }
        return vec4(0.0);
    }

    // Tüm 3B Voksel Blokları (8x8x8 mikro-voksel küp: p in [2..9])
    if (all(greaterThanEqual(p, ivec3(2))) && all(lessThanEqual(p, ivec3(9)))) {
        vec3 col = vec3(0.54, 0.56, 0.58);
        float mat_flag = 1.0;
        if (item_id == 1u) { // STONE
            float band = float((p.y / 2) & 1) * 0.06;
            col = mix(vec3(0.52, 0.54, 0.56), vec3(0.40, 0.42, 0.45), n * 0.75) + band;
        } else if (item_id == 2u) { // WOOD
            float grain = float((p.y + (p.x & 1)) & 1) * 0.08;
            col = mix(vec3(0.54, 0.37, 0.22), vec3(0.38, 0.25, 0.14), n * 0.6 + grain);
        } else if (item_id == 3u) { // RED_SANDSTONE
            col = mix(vec3(0.76, 0.40, 0.24), vec3(0.58, 0.28, 0.16), n * 0.7 + float(p.y & 1) * 0.15);
        } else if (item_id == 4u) { // BASALT
            col = mix(vec3(0.28, 0.29, 0.34), vec3(0.18, 0.19, 0.23), n * 0.8);
        } else if (item_id == 5u) { // DIRT
            col = mix(vec3(0.42, 0.30, 0.20), vec3(0.30, 0.20, 0.13), n * 0.85);
        } else if (item_id == 6u) { // GRASS (üst 2 katman yeşil çimen, altı toprak)
            if (p.y >= 8) {
                col = mix(vec3(0.26, 0.58, 0.22), vec3(0.18, 0.44, 0.16), n * 0.8);
            } else {
                col = mix(vec3(0.42, 0.30, 0.20), vec3(0.30, 0.20, 0.13), n * 0.85);
            }
        } else if (item_id == 7u) { // SAND
            col = mix(vec3(0.84, 0.75, 0.52), vec3(0.72, 0.63, 0.42), n * 0.7);
        } else if (item_id == 8u) { // SNOW
            col = mix(vec3(0.92, 0.95, 0.99), vec3(0.80, 0.86, 0.94), n * 0.5);
        } else if (item_id == 9u) { // PACKED_ICE
            col = mix(vec3(0.54, 0.82, 0.98), vec3(0.38, 0.68, 0.90), n * 0.6);
            mat_flag = 3.0;
        } else if (item_id == 11u) { // MIRROR
            col = mix(vec3(0.82, 0.90, 0.98), vec3(0.62, 0.74, 0.86), n * 0.4);
            mat_flag = 3.0;
        } else if (item_id == 12u) { // PRISM
            col = mix(vec3(0.32, 0.88, 0.98), vec3(0.66, 0.44, 0.96), float(p.x + p.y) / 18.0);
            mat_flag = 3.0;
        }
        return vec4(col, mat_flag);
    }
    return vec4(0.0);
}

void main() {
    // HUD + Nisangah veya ESC Duraklatma/Ayarlar Menusu katmani (alpha harmanlamali)
    ivec2 pixel = ivec2(gl_FragCoord.xy);
    ivec2 img_size = ivec2(scene.screen_hud_params.xy);
    bool menu_open = (pc.mode_pad.y > 0.5);

    if (menu_open) {
        ivec2 origin = (img_size - ivec2(512, 480)) / 2;
        ivec2 lp = pixel - origin;

        if (lp.x >= 0 && lp.x < 512 && lp.y >= 0 && lp.y < 480) {
            uint idx = uint(lp.y * 512 + lp.x);
            uint code = (hud_data[idx >> 2u] >> ((idx & 3u) * 8u)) & 0xFFu;
            if (code == 1u) {
                out_color = vec4(0.118, 0.133, 0.169, 0.46);
                return;
            } else if (code == 2u) {
                out_color = vec4(0.080, 0.090, 0.115, 0.54);
                return;
            } else if (code == 3u) {
                out_color = vec4(0.96, 0.97, 0.99, 1.0);
                return;
            } else if (code == 4u) {
                out_color = vec4(0.94, 0.96, 1.00, 1.0);
                return;
            } else if (code == 5u) {
                out_color = vec4(0.52, 0.92, 0.64, 1.0);
                return;
            } else if (code == 6u) {
                out_color = vec4(0.150, 0.170, 0.215, 0.46);
                return;
            } else if (code == 7u) {
                out_color = vec4(0.260, 0.295, 0.365, 0.66);
                return;
            } else if (code == 8u) {
                out_color = vec4(1.00, 1.00, 1.00, 0.25);
                return;
            } else if (code == 9u) {
                out_color = vec4(0.92, 0.42, 0.40, 1.0);
                return;
            } else if (code == 10u) {
                out_color = vec4(0.118, 0.133, 0.169, 0.50);
                return;
            } else if (code == 11u) {
                out_color = vec4(1.00, 1.00, 1.00, 0.78);
                return;
            } else if (code == 12u) {
                out_color = vec4(0.76, 0.80, 0.86, 0.88);
                return;
            } else if (code == 13u) {
                out_color = vec4(0.080, 0.090, 0.115, 0.64);
                return;
            } else if (code == 14u) {
                out_color = vec4(0.68, 0.48, 0.28, 1.0);
                return;
            } else if (code == 15u) {
                out_color = vec4(0.38, 0.24, 0.14, 1.0);
                return;
            } else if (code >= 16u && code <= 35u) {
                // 2B Dünya Haritası (M tuşu + 4 Aşamalı Oluşum) kartografik & tektonik palet
                const vec3 MAP_PAL[20] = vec3[20](
                    vec3(0.03, 0.11, 0.30), // 16: Derin okyanus
                    vec3(0.06, 0.24, 0.44), // 17: Sığ kıta sahanlığı
                    vec3(0.09, 0.46, 0.54), // 18: Tropikal turkuaz resif
                    vec3(0.76, 0.86, 0.95), // 19: Kutup deniz buzu
                    vec3(0.94, 0.96, 1.00), // 20: Kutup buzulu / kar
                    vec3(0.42, 0.39, 0.31), // 21: Arktik tundra
                    vec3(0.14, 0.29, 0.16), // 22: Kuzey tayga
                    vec3(0.20, 0.44, 0.15), // 23: Ilıman orman / ova
                    vec3(0.08, 0.34, 0.10), // 24: Ekvator yağmur ormanı
                    vec3(0.56, 0.52, 0.24), // 25: Savan / step
                    vec3(0.84, 0.72, 0.46), // 26: Altın çöl / kumsal
                    vec3(0.66, 0.40, 0.25), // 27: Kızıl çöl kanyonu
                    vec3(0.46, 0.43, 0.40), // 28: Alp kayalık dağ
                    vec3(0.32, 0.42, 0.56), // 29: Enlem / Ekvator ızgara çizgisi
                    vec3(0.98, 0.22, 0.14), // 30: Şiddetli çarpışma / deprem fay hattı (kırmızı)
                    vec3(0.98, 0.62, 0.16), // 31: Orta fay / sıcak ekvator (turuncu)
                    vec3(0.18, 0.82, 0.96), // 32: Ayrılan rift / soğuk-nemli (camgöbeği)
                    vec3(0.22, 0.26, 0.38), // 33: Okyanusal levha (koyu arduvaz)
                    vec3(0.36, 0.42, 0.34), // 34: Kıtasal levha (zeytin-gri)
                    vec3(0.68, 0.26, 0.78)  // 35: Yüksek volkanik / aşırı nem (mor)
                );
                out_color = vec4(MAP_PAL[code - 16u], 1.0);
                return;
            } else if (code >= 40u && code <= 52u) {
                // Envanter 12x12 voksel piksel-sanat eşya ikon paleti (MAP_PAL 16..35 ile çakışmaz)
                const vec3 ICON_PAL[13] = vec3[13](
                    vec3(0.68, 0.48, 0.28), // 40: wood plank
                    vec3(0.38, 0.24, 0.14), // 41: dark bark
                    vec3(0.58, 0.60, 0.64), // 42: stone grey
                    vec3(0.38, 0.40, 0.44), // 43: stone dark
                    vec3(0.30, 0.72, 0.28), // 44: grass green
                    vec3(0.88, 0.78, 0.52), // 45: sand gold
                    vec3(0.24, 0.25, 0.30), // 46: basalt dark
                    vec3(0.92, 0.96, 1.00), // 47: snow white
                    vec3(1.00, 0.56, 0.14), // 48: flame orange
                    vec3(1.00, 0.92, 0.38), // 49: flame yellow
                    vec3(0.26, 0.94, 0.56), // 50: emerald glow
                    vec3(0.32, 0.76, 1.00), // 51: cool crystal
                    vec3(0.76, 0.80, 0.86)  // 52: iron/tool steel
                );
                out_color = vec4(ICON_PAL[code - 40u], 1.0);
                return;
            }
        }
        // Panel dışı hafif yarı-saydam karartma
        out_color = vec4(0.06, 0.07, 0.09, 0.26);
        return;
    }

    // 1. Minimalist 12x12 px, 1px inceliğinde nişangah (tasarım rehberi: 12x12 px, 1px thickness)
    ivec2 center = img_size / 2;
    ivec2 d = abs(pixel - center);
    bool ch_dot = (d.x == 0 && d.y == 0);
    bool ch_arm = ((d.x >= 3 && d.x <= 6) && d.y == 0) || ((d.y >= 3 && d.y <= 6) && d.x == 0);
    if (ch_dot || ch_arm) {
        out_color = vec4(1.00, 1.00, 1.00, 0.88);
        return;
    }

    // 2. Ekran altında ortalı 9-slotlu Hotbar HUD (hud_data satır 380..480 -> toast + banner + 9 slot!)
    {
        ivec2 hb_orig = ivec2((img_size.x - 512) / 2, img_size.y - 104);
        ivec2 hp = pixel - hb_orig;
        if (hp.x >= 0 && hp.x < 512 && hp.y >= 0 && hp.y < 100) {
            uint idx = uint((380 + hp.y) * 512 + hp.x);
            uint code = (hud_data[idx >> 2u] >> ((idx & 3u) * 8u)) & 0xFFu;
            if (code == 1u) {
                out_color = vec4(0.118, 0.133, 0.169, 0.45);
                return;
            } else if (code == 2u) {
                out_color = vec4(0.080, 0.090, 0.115, 0.56);
                return;
            } else if (code == 3u) {
                out_color = vec4(0.96, 0.97, 0.99, 1.0);
                return;
            } else if (code == 4u) {
                out_color = vec4(0.94, 0.96, 1.00, 1.0);
                return;
            } else if (code == 5u) {
                out_color = vec4(0.52, 0.92, 0.64, 1.0);
                return;
            } else if (code == 6u) {
                out_color = vec4(0.150, 0.170, 0.215, 0.45);
                return;
            } else if (code == 7u) {
                out_color = vec4(0.260, 0.295, 0.365, 0.62);
                return;
            } else if (code == 8u) {
                out_color = vec4(1.00, 1.00, 1.00, 0.25);
                return;
            } else if (code == 9u) {
                out_color = vec4(0.92, 0.42, 0.40, 1.0);
                return;
            } else if (code == 10u) {
                out_color = vec4(0.118, 0.133, 0.169, 0.50);
                return;
            } else if (code == 11u) {
                out_color = vec4(1.00, 1.00, 1.00, 0.78);
                return;
            } else if (code == 12u) {
                out_color = vec4(0.76, 0.80, 0.86, 0.88);
                return;
            } else if (code == 13u) {
                out_color = vec4(0.080, 0.090, 0.115, 0.62);
                return;
            } else if ((code >= 40u && code <= 52u) || (code >= 14u && code <= 26u)) {
                const vec3 ICON_PAL[13] = vec3[13](
                    vec3(0.68, 0.48, 0.28), // wood plank
                    vec3(0.38, 0.24, 0.14), // dark bark
                    vec3(0.58, 0.60, 0.64), // stone grey
                    vec3(0.38, 0.40, 0.44), // stone dark
                    vec3(0.30, 0.72, 0.28), // grass green
                    vec3(0.88, 0.78, 0.52), // sand gold
                    vec3(0.24, 0.25, 0.30), // basalt dark
                    vec3(0.92, 0.96, 1.00), // snow white
                    vec3(1.00, 0.56, 0.14), // flame orange
                    vec3(1.00, 0.92, 0.38), // flame yellow
                    vec3(0.26, 0.94, 0.56), // emerald glow
                    vec3(0.32, 0.76, 1.00), // cool crystal
                    vec3(0.76, 0.80, 0.86)  // iron/tool steel
                );
                uint ci = (code >= 40u) ? (code - 40u) : (code - 14u);
                out_color = vec4(ICON_PAL[ci], 1.0);
                return;
            }
        }
    }

    // 3. Ekranın sol altında Minecraft tarzı Sohbet & Komut Konsolu (hud_data satır 200..372)
    {
        ivec2 con_orig = ivec2(16, img_size.y - 284);
        ivec2 cp = pixel - con_orig;
        if (cp.x >= 0 && cp.x < 512 && cp.y >= 0 && cp.y < 172) {
            uint idx = uint((200 + cp.y) * 512 + cp.x);
            uint code = (hud_data[idx >> 2u] >> ((idx & 3u) * 8u)) & 0xFFu;
            if (code == 1u) {
                out_color = vec4(0.03, 0.05, 0.09, 0.80);
                return;
            } else if (code == 2u) {
                out_color = vec4(0.01, 0.02, 0.04, 0.90);
                return;
            } else if (code == 3u) {
                out_color = vec4(0.96, 0.98, 1.00, 1.0);
                return;
            } else if (code == 4u) {
                out_color = vec4(1.00, 0.86, 0.38, 1.0);
                return;
            } else if (code == 5u) {
                out_color = vec4(0.42, 0.95, 0.58, 1.0);
                return;
            } else if (code == 8u) {
                out_color = vec4(0.96, 0.80, 0.42, 0.92);
                return;
            } else if (code == 9u) {
                out_color = vec4(0.98, 0.38, 0.36, 1.0);
                return;
            } else if (code == 11u) {
                out_color = vec4(0.32, 0.88, 0.98, 1.0);
                return;
            } else if (code == 12u) {
                out_color = vec4(0.68, 0.75, 0.86, 1.0);
                return;
            } else if (code == 13u) {
                out_color = vec4(0.02, 0.04, 0.08, 0.95);
                return;
            }
        }
    }

    // 3b. Crosshair sağ kenarında bakılan hedef etiketi (hud_data satır 176..200)
    {
        ivec2 tip_orig = ivec2(img_size.x / 2 + 18, img_size.y / 2 - 11);
        ivec2 tp = pixel - tip_orig;
        if (tp.x >= 0 && tp.x < 380 && tp.y >= 0 && tp.y < 24) {
            uint idx = uint((176 + tp.y) * 512 + tp.x);
            uint code = (hud_data[idx >> 2u] >> ((idx & 3u) * 8u)) & 0xFFu;
            if (code == 1u) {
                out_color = vec4(0.03, 0.05, 0.09, 0.80);
                return;
            } else if (code == 2u) {
                out_color = vec4(0.01, 0.02, 0.04, 0.92);
                return;
            } else if (code == 3u) {
                out_color = vec4(0.96, 0.98, 1.00, 1.0);
                return;
            } else if (code == 4u) {
                out_color = vec4(1.00, 0.86, 0.38, 1.0);
                return;
            } else if (code == 5u) {
                out_color = vec4(0.42, 0.95, 0.58, 1.0);
                return;
            } else if (code == 9u) {
                out_color = vec4(0.98, 0.38, 0.36, 1.0);
                return;
            } else if (code == 11u) {
                out_color = vec4(0.32, 0.88, 0.98, 1.0);
                return;
            } else if (code == 12u) {
                out_color = vec4(0.68, 0.75, 0.86, 1.0);
                return;
            }
        }
    }

    // 4. Sol Üst (y=0..176) & Sağ Üst (y=480..656) Temiz İki Sütunlu Debug HUD (Voxelia / F3 tarzı)
    if (scene.screen_hud_params.z > 0.5 && pixel.y < 176) {
        uint code = 0u;
        if (pixel.x < 512) {
            uint idx = uint(pixel.y * 512 + pixel.x);
            code = (hud_data[idx >> 2u] >> ((idx & 3u) * 8u)) & 0xFFu;
        } else if (pixel.x >= img_size.x - 512) {
            int rx = pixel.x - (img_size.x - 512);
            uint idx = uint((480 + pixel.y) * 512 + rx);
            code = (hud_data[idx >> 2u] >> ((idx & 3u) * 8u)) & 0xFFu;
        }
        if (code == 1u) {
            out_color = vec4(0.05, 0.07, 0.11, 0.56);
            return;
        } else if (code == 2u) {
            out_color = vec4(0.0, 0.0, 0.0, 0.72);
            return;
        } else if (code == 3u) {
            out_color = vec4(0.96, 0.98, 1.00, 1.0);
            return;
        } else if (code == 4u) {
            out_color = vec4(1.00, 0.88, 0.45, 1.0);
            return;
        } else if (code == 5u) {
            out_color = vec4(0.55, 1.00, 0.62, 1.0);
            return;
        } else if (code == 9u) {
            out_color = vec4(0.98, 0.42, 0.38, 1.0);
            return;
        } else if (code == 11u) {
            out_color = vec4(0.42, 0.90, 0.98, 1.0);
            return;
        } else if (code == 12u) {
            out_color = vec4(0.76, 0.80, 0.88, 0.95);
            return;
        }
    }

    // 5. Oyun İçi HUD Katmanları (Saat/Mevsim, Üst-Orta Pusula, Sol-Alt Hayatta Kalma, Sağ-Üst Harita)
    {
        // 5a. Üst-Orta Pusula (hud_data y=656..720, x=224..512 -> 288x64)
        ivec2 comp_orig = ivec2((img_size.x - 288) / 2, 10);
        ivec2 cop = pixel - comp_orig;
        if (cop.x >= 0 && cop.x < 288 && cop.y >= 0 && cop.y < 64) {
            uint idx = uint((656 + cop.y) * 512 + (224 + cop.x));
            uint code = (hud_data[idx >> 2u] >> ((idx & 3u) * 8u)) & 0xFFu;
            if (code != 0u) {
                vec4 c = decode_gameplay_hud(code);
                if (c.a > 0.0) {
                    out_color = c;
                    return;
                }
            }
        }

        // 5b. Sol-Alt Hayatta Kalma Göstergeleri (hud_data y=720..792, x=0..260 -> 260x72)
        ivec2 vit_orig = ivec2(16, img_size.y - 84);
        ivec2 vp = pixel - vit_orig;
        if (vp.x >= 0 && vp.x < 260 && vp.y >= 0 && vp.y < 72) {
            uint idx = uint((720 + vp.y) * 512 + vp.x);
            uint code = (hud_data[idx >> 2u] >> ((idx & 3u) * 8u)) & 0xFFu;
            if (code != 0u) {
                vec4 c = decode_gameplay_hud(code);
                if (c.a > 0.0) {
                    out_color = c;
                    return;
                }
            }
        }

        // 5b2. Sağ-Alt Eşya / Olay Bildirimleri (hud_data y=720..792, x=260..512 -> 252x72)
        ivec2 toast_orig = ivec2(img_size.x - 268, img_size.y - 252);
        ivec2 tp = pixel - toast_orig;
        if (tp.x >= 0 && tp.x < 252 && tp.y >= 0 && tp.y < 72) {
            uint idx = uint((720 + tp.y) * 512 + (260 + tp.x));
            uint code = (hud_data[idx >> 2u] >> ((idx & 3u) * 8u)) & 0xFFu;
            if (code != 0u) {
                vec4 c = decode_gameplay_hud(code);
                if (c.a > 0.0) {
                    out_color = c;
                    return;
                }
            }
        }

        // 5b3. Sağ-Alt Gerçek 3B Voxel Raymarched Elde Tutulan Eşya (alet, blok veya alevli meşale)
        {
            uint held_code = read_hud_byte(500, 951);
            if (held_code > 0u) {
                ivec2 held_orig = ivec2(img_size.x - 304, img_size.y - 288);
                ivec2 hp = pixel - held_orig;
                if (hp.x >= 0 && hp.x < 296 && hp.y >= 0 && hp.y < 296) {
                    uint item_id = held_code - 1u;
                    float bob_amp = float(read_hud_byte(501, 951)) / 255.0;
                    float swinging = float(read_hud_byte(502, 951)) / 255.0;
                    float t_now = scene.cam_pos_time.w;

                    vec2 uv_h = (vec2(hp) / 296.0) * 2.0 - 1.0;
                    float bob_x = cos(t_now * 7.8) * 0.065 * bob_amp;
                    float bob_y = abs(sin(t_now * 7.8)) * 0.075 * bob_amp;
                    float swing_val = (swinging > 0.5) ? max(0.0, sin(t_now * 14.5)) : 0.0;

                    // 3B kamera ışını (ekran +Y aşağı olduğundan -uv_h.y yukarı bakar)
                    vec3 ro = vec3(0.0 - bob_x, 0.15 + bob_y, 2.38 - swing_val * 0.28);
                    vec3 rd = normalize(vec3(uv_h.x * 0.72, -uv_h.y * 0.72, -1.42));

                    // Eşya türüne göre doğal 3B tutuş açısı + vuruş rotasyonu
                    float yaw_a = (item_id == 10u) ? 0.25 : ((item_id == 0u || item_id >= 13u) ? -0.42 : 0.62);
                    float pitch_a = (item_id == 10u) ? -0.14 : ((item_id == 0u || item_id >= 13u) ? -0.18 : 0.34);
                    pitch_a -= swing_val * 0.68;
                    yaw_a += swing_val * 0.32;

                    // Işını 3B lokal [0, 12]^3 voksel uzayına döndür
                    ro.yz = rot2d(pitch_a) * ro.yz;
                    rd.yz = rot2d(pitch_a) * rd.yz;
                    ro.xz = rot2d(yaw_a) * ro.xz;
                    rd.xz = rot2d(yaw_a) * rd.xz;

                    // [-1, 1] -> [0, 12] voksel uzayı
                    vec3 v_ro = ro * 6.0 + vec3(6.0);
                    vec3 inv_rd = 1.0 / mix(rd, vec3(1e-5), lessThan(abs(rd), vec3(1e-5)));
                    vec3 t0 = (vec3(0.0) - v_ro) * inv_rd;
                    vec3 t1 = (vec3(12.0) - v_ro) * inv_rd;
                    vec3 tmin_v = min(t0, t1);
                    vec3 tmax_v = max(t0, t1);
                    float t_enter = max(max(tmin_v.x, tmin_v.y), max(tmin_v.z, 0.0));
                    float t_exit = min(min(tmax_v.x, tmax_v.y), tmax_v.z);

                    if (t_exit > t_enter) {
                        vec3 pos = v_ro + rd * (t_enter + 0.001);
                        ivec3 cell = ivec3(floor(pos));
                        ivec3 step_d = ivec3(sign(rd));
                        vec3 t_delta = abs(inv_rd);
                        vec3 t_max = ((vec3(cell) + max(vec3(step_d), vec3(0.0))) - pos) * inv_rd;
                        vec3 face_n = vec3(0.0, 1.0, 0.0);
                        if (tmin_v.x >= tmin_v.y && tmin_v.x >= tmin_v.z) face_n = vec3(-sign(rd.x), 0.0, 0.0);
                        else if (tmin_v.y >= tmin_v.z) face_n = vec3(0.0, -sign(rd.y), 0.0);
                        else face_n = vec3(0.0, 0.0, -sign(rd.z));

                        for (int s = 0; s < 36; s++) {
                            if (any(lessThan(cell, ivec3(0))) || any(greaterThanEqual(cell, ivec3(12)))) {
                                break;
                            }
                            vec4 vox = sample_held_voxel(cell, item_id, t_now);
                            if (vox.a > 0.5) {
                                // Gerçek 3B dünya ışıklandırması (güneş yönü + gece/gündüz + meşale alevi)
                                vec3 col = vox.rgb;
                                if (vox.a < 1.5 || vox.a > 2.5) {
                                    float day_t = smoothstep(-0.18, 0.25, scene.sun_dir_intensity.y);
                                    vec3 ldir = normalize(vec3(0.45, 0.78, 0.42));
                                    float ndl = max(dot(face_n, ldir), 0.0);
                                    float amb = mix(0.24, 0.44, day_t);
                                    float diff = ndl * mix(0.28, 0.78, day_t);
                                    float side_shade = (face_n.y > 0.5) ? 1.06 : ((face_n.x != 0.0) ? 0.90 : 0.78);
                                    vec3 lit = col * (amb + diff) * side_shade;
                                    // Meşale ahşap sapının üstüne kendi ateşinden sıcak ışık vur
                                    if (item_id == 10u) {
                                        float to_flame = clamp(1.0 - max(8.5 - float(cell.y), 0.0) / 7.0, 0.0, 1.0);
                                        float flk = 0.88 + 0.12 * sin(t_now * 15.0);
                                        lit += col * vec3(1.0, 0.55, 0.18) * to_flame * (0.45 + 0.45 * max(face_n.y, 0.0)) * flk;
                                    }
                                    // Parlak buz/ayna/prizma specular
                                    if (vox.a > 2.5) {
                                        vec3 hdir = normalize(ldir - rd);
                                        float spec = pow(max(dot(face_n, hdir), 0.0), 20.0);
                                        lit += vec3(0.75, 0.88, 1.0) * spec * 0.55;
                                    }
                                    col = lit;
                                }
                                out_color = vec4(clamp(col, vec3(0.0), vec3(1.0)), 1.0);
                                return;
                            }
                            if (t_max.x < t_max.y) {
                                if (t_max.x < t_max.z) {
                                    cell.x += step_d.x;
                                    t_max.x += t_delta.x;
                                    face_n = vec3(-float(step_d.x), 0.0, 0.0);
                                } else {
                                    cell.z += step_d.z;
                                    t_max.z += t_delta.z;
                                    face_n = vec3(0.0, 0.0, -float(step_d.z));
                                }
                            } else {
                                if (t_max.y < t_max.z) {
                                    cell.y += step_d.y;
                                    t_max.y += t_delta.y;
                                    face_n = vec3(0.0, -float(step_d.y), 0.0);
                                } else {
                                    cell.z += step_d.z;
                                    t_max.z += t_delta.z;
                                    face_n = vec3(0.0, 0.0, -float(step_d.z));
                                }
                            }
                        }
                    }
                }
            }
        }

        // 5c. Sol-Üst Saat/Güneş-Ay/Mevsim/Derece & 5d. Sağ-Üst Kare Mini Harita (F3 kapalıyken)
        if (scene.screen_hud_params.z <= 0.5) {
            ivec2 clk_orig = ivec2(16, 14);
            ivec2 clp = pixel - clk_orig;
            if (clp.x >= 0 && clp.x < 224 && clp.y >= 0 && clp.y < 64) {
                uint idx = uint((656 + clp.y) * 512 + clp.x);
                uint code = (hud_data[idx >> 2u] >> ((idx & 3u) * 8u)) & 0xFFu;
                if (code != 0u) {
                    vec4 c = decode_gameplay_hud(code);
                    if (c.a > 0.0) {
                        out_color = c;
                        return;
                    }
                }
            }

            ivec2 map_orig = ivec2(img_size.x - 166, 14);
            ivec2 mp = pixel - map_orig;
            if (mp.x >= 0 && mp.x < 152 && mp.y >= 0 && mp.y < 160) {
                uint idx = uint((792 + mp.y) * 512 + mp.x);
                uint code = (hud_data[idx >> 2u] >> ((idx & 3u) * 8u)) & 0xFFu;
                if (code != 0u) {
                    vec4 c = decode_gameplay_hud(code);
                    if (c.a > 0.0) {
                        out_color = c;
                        return;
                    }
                }
            }
        }
    }

    // Not: mode = 3.0 oyma önizlemesi artık havada yüzen küre yerine doğrudan `voxel_mesh.frag` ve `flora.frag`
    // içinde kırılacak gerçek 12.5 cm voksel kutularının yüzeyi üzerine çizilir!

    // 3B hologram önizlemeleri (6.25 cm mikro-voksel, malzeme renkli, hafif yanıp sönen, gömülü kısım kırmızı)
    // w = 1.0 + packed * 0.0001 (1.0000..=1.4095):
    //   bits 0..2 : shape_id (0=Kutu, 1=Küre, 2=Boş Kutu, 3=Rampa, 4=Silindir, 5=Boş Silindir, 6=Koni)
    //   bits 3..4 : ramp_yaw (0=+X, 1=-X, 2=+Z, 3=-Z)
    //   bit  5    : ramp_inverted
    //   bits 6..7 : p_state (0=canlı malzeme, 1=çek-doldur/kilitli/şablon, 2=geçersiz kırmızı)
    //   bits 8..11: mat_idx (0..=11 BUILD_MATERIALS indeksi)
    if (scene.brush_sphere.w > 0.01 && scene.brush_sphere.w < 2.5) {
        const float MICRO_VOX = 0.0625;
        vec2 ndc = v_uv * 2.0 - 1.0;
        vec4 p_far = scene.inv_view_proj * vec4(ndc, 0.5, 1.0);
        vec3 rd = normalize(p_far.xyz / p_far.w);
        // Standart-Z (near=0, far=1): sahne derinliğini kamera-göreli mesafeye çevir.
        float raw_depth = texture(depth_tex, v_uv).r;
        float scene_dist = 1e6;
        if (raw_depth < 0.9999995) {
            vec4 scene_p = scene.inv_view_proj * vec4(ndc, raw_depth, 1.0);
            scene_dist = length(scene_p.xyz / scene_p.w);
        }
        vec3 b_center = scene.brush_sphere.xyz;
        float bm = scene.brush_sphere.w;
        bool is_mc_outline = (bm > 2.25 && bm < 2.75);
        uint packed = uint(max(0.0, round((bm - 1.0) * 10000.0)));
        uint shape_id = is_mc_outline ? 0u : (packed & 7u);
        uint ramp_yaw = (packed >> 3u) & 3u;
        bool ramp_inv = ((packed >> 5u) & 1u) != 0u;
        uint p_state = is_mc_outline ? 0u : ((packed >> 6u) & 3u);
        uint mat_code = (packed >> 8u) & 15u;
        bool is_invalid_build = (p_state == 2u);
        bool is_highlight_state = (p_state == 1u);

        vec3 he = max(scene.point_light_meta.yzw, vec3(0.03125));
        float t_anim = scene.cam_pos_time.w;
        // Lay of the Land tarzı yumuşak yanıp sönme: bloğun gerçek rengini gösterip arkayı da okutur.
        float pulse = is_invalid_build
            ? (0.45 + 0.55 * abs(sin(t_anim * 4.5)))
            : (is_highlight_state
                ? (0.58 + 0.34 * sin(t_anim * 3.4))
                : (0.46 + 0.34 * sin(t_anim * 2.4)));
        float preview_vis = 0.78 * pulse;
        vec3 mat_col = build_mat_color(mat_code);
        vec3 fill_c = is_invalid_build ? vec3(0.98, 0.22, 0.16) : mat_col;
        vec3 edge_c = is_invalid_build
            ? vec3(1.0, 0.60, 0.42)
            : (is_highlight_state
                ? mix(mat_col, vec3(1.0, 0.92, 0.52), 0.75)
                : mix(mat_col, vec3(0.90, 0.98, 1.0), 0.55));

        // 1) KÜRE (shape_id == 1) — birebir 6.25 cm mikro-voksel küplerden oluşur (pürüzsüz yok!)
        if (shape_id == 1u) {
            float r = he.x;
            float b_dot = dot(b_center, rd);
            vec3 closest = rd * max(b_dot, 0.0) - b_center;
            float d2 = dot(closest, closest);
            if (b_dot > 0.05 && d2 <= r * r) {
                float th = sqrt(max(r * r - d2, 0.0));
                float t_enter = max(b_dot - th - MICRO_VOX * 1.5, 0.05);
                float t_exit = b_dot + th + MICRO_VOX;
                float vs = MICRO_VOX;
                float step_t = vs * 0.42;
                bool hit = false;
                vec3 cell_id = vec3(0.0);
                float t = t_enter;
                for (int i = 0; i < 160; ++i) {
                    if (t > t_exit) break;
                    vec3 q = rd * t - b_center;
                    cell_id = floor(q / vs);
                    vec3 cell_c = (cell_id + 0.5) * vs;
                    if (length(cell_c) <= r) {
                        hit = true;
                        break;
                    }
                    t += step_t;
                }
                if (hit) {
                    vec3 cube_min = b_center + cell_id * vs;
                    vec3 cube_max = cube_min + vec3(vs);
                    vec3 srd = vec3(
                        abs(rd.x) < 1e-6 ? (rd.x >= 0.0 ? 1e-6 : -1e-6) : rd.x,
                        abs(rd.y) < 1e-6 ? (rd.y >= 0.0 ? 1e-6 : -1e-6) : rd.y,
                        abs(rd.z) < 1e-6 ? (rd.z >= 0.0 ? 1e-6 : -1e-6) : rd.z
                    );
                    vec3 c0 = cube_min / srd;
                    vec3 c1 = cube_max / srd;
                    vec3 clo = min(c0, c1);
                    float tc = max(max(clo.x, clo.y), max(clo.z, 0.05));
                    vec3 hit_pos = rd * tc;
                    vec3 hp = hit_pos - cube_min;
                    vec3 ff = clamp(hp / vs, 0.0, 1.0);
                    vec3 df = abs(ff - 0.5);
                    float edge;
                    vec3 nrm;
                    if (df.x >= df.y && df.x >= df.z) {
                        edge = min(min(ff.y, 1.0 - ff.y), min(ff.z, 1.0 - ff.z));
                        nrm = vec3(rd.x > 0.0 ? -1.0 : 1.0, 0.0, 0.0);
                    } else if (df.y >= df.z) {
                        edge = min(min(ff.x, 1.0 - ff.x), min(ff.z, 1.0 - ff.z));
                        nrm = vec3(0.0, rd.y > 0.0 ? -1.0 : 1.0, 0.0);
                    } else {
                        edge = min(min(ff.x, 1.0 - ff.x), min(ff.y, 1.0 - ff.y));
                        nrm = vec3(0.0, 0.0, rd.z > 0.0 ? -1.0 : 1.0);
                    }
                    float border = 1.0 - smoothstep(0.055, 0.14, edge);
                    float light = 0.72 + 0.28 * clamp(dot(nrm, normalize(vec3(0.35, 0.75, 0.55))), 0.0, 1.0);
                    vec3 col_s = mix(fill_c * light, edge_c, border * 0.78);
                    col_s = shade_buried(col_s, tc, scene_dist, t_anim);
                    float alpha_s = (0.36 + border * 0.34) * preview_vis * depth_vis(tc, scene_dist);
                    out_color = vec4(col_s, clamp(alpha_s, 0.0, 0.86));
                    return;
                }
                discard;
            }
            discard;
        }

        // 2) SİLİNDİR (shape_id == 4) — birebir 6.25 cm mikro-voksel küplerden oluşur (pürüzsüz yok!)
        if (shape_id == 4u) {
            float rx = max(he.x, 0.03125);
            float rz = max(he.z, 0.03125);
            vec3 ro = -b_center;
            vec2 o2 = vec2(ro.x / rx, ro.z / rz);
            vec2 d2 = vec2(rd.x / rx, rd.z / rz);
            float qa = dot(d2, d2);
            float qb = dot(o2, d2);
            float qc = dot(o2, o2) - 1.0;
            float t_cyl_lo = -1e9;
            float t_cyl_hi = 1e9;
            if (qa > 1e-8) {
                float disc = qb * qb - qa * qc;
                if (disc < 0.0) discard;
                float sq = sqrt(disc);
                t_cyl_lo = (-qb - sq) / qa;
                t_cyl_hi = (-qb + sq) / qa;
            } else if (qc > 0.0) {
                discard;
            }
            float srd_y = abs(rd.y) < 1e-6 ? (rd.y >= 0.0 ? 1e-6 : -1e-6) : rd.y;
            float ty0 = (b_center.y - he.y) / srd_y;
            float ty1 = (b_center.y + he.y) / srd_y;
            float t_enter = max(max(t_cyl_lo, min(ty0, ty1)) - MICRO_VOX * 1.5, 0.05);
            float t_exit = min(t_cyl_hi, max(ty0, ty1)) + MICRO_VOX;
            if (t_exit > t_enter) {
                float vs = MICRO_VOX;
                float step_t = vs * 0.42;
                bool hit = false;
                vec3 cell_id = vec3(0.0);
                float t = t_enter;
                for (int i = 0; i < 160; ++i) {
                    if (t > t_exit) break;
                    vec3 q = rd * t - b_center;
                    cell_id = floor(q / vs);
                    vec3 cc = (cell_id + 0.5) * vs;
                    float rn = (cc.x * cc.x) / (rx * rx) + (cc.z * cc.z) / (rz * rz);
                    if (abs(cc.y) <= he.y && rn <= 1.0) {
                        hit = true;
                        break;
                    }
                    t += step_t;
                }
                if (hit) {
                    vec3 cube_min = b_center + cell_id * vs;
                    vec3 cube_max = cube_min + vec3(vs);
                    vec3 srd = vec3(
                        abs(rd.x) < 1e-6 ? (rd.x >= 0.0 ? 1e-6 : -1e-6) : rd.x,
                        abs(rd.y) < 1e-6 ? (rd.y >= 0.0 ? 1e-6 : -1e-6) : rd.y,
                        abs(rd.z) < 1e-6 ? (rd.z >= 0.0 ? 1e-6 : -1e-6) : rd.z
                    );
                    vec3 c0 = cube_min / srd;
                    vec3 c1 = cube_max / srd;
                    vec3 clo = min(c0, c1);
                    float tc = max(max(clo.x, clo.y), max(clo.z, 0.05));
                    vec3 hit_pos = rd * tc;
                    vec3 hp = hit_pos - cube_min;
                    vec3 ff = clamp(hp / vs, 0.0, 1.0);
                    vec3 df = abs(ff - 0.5);
                    float edge;
                    vec3 nrm;
                    if (df.x >= df.y && df.x >= df.z) {
                        edge = min(min(ff.y, 1.0 - ff.y), min(ff.z, 1.0 - ff.z));
                        nrm = vec3(rd.x > 0.0 ? -1.0 : 1.0, 0.0, 0.0);
                    } else if (df.y >= df.z) {
                        edge = min(min(ff.x, 1.0 - ff.x), min(ff.z, 1.0 - ff.z));
                        nrm = vec3(0.0, rd.y > 0.0 ? -1.0 : 1.0, 0.0);
                    } else {
                        edge = min(min(ff.x, 1.0 - ff.x), min(ff.y, 1.0 - ff.y));
                        nrm = vec3(0.0, 0.0, rd.z > 0.0 ? -1.0 : 1.0);
                    }
                    vec3 pf = hit_pos - b_center;
                    bool on_rim = abs(abs(pf.y) - he.y) < MICRO_VOX * 1.1;
                    float border = 1.0 - smoothstep(0.055, 0.14, edge);
                    float light = 0.72 + 0.28 * clamp(dot(nrm, normalize(vec3(0.35, 0.75, 0.55))), 0.0, 1.0);
                    vec3 col_c = mix(fill_c * light, edge_c, max(border * 0.78, on_rim ? 0.55 : 0.0));
                    col_c = shade_buried(col_c, tc, scene_dist, t_anim);
                    float alpha_c = (0.34 + border * 0.32 + (on_rim ? 0.14 : 0.0)) * preview_vis * depth_vis(tc, scene_dist);
                    out_color = vec4(col_c, clamp(alpha_c, 0.0, 0.86));
                    return;
                }
                discard;
            }
            discard;
        }

        // 2b) BOŞ SİLİNDİR (shape_id == 5) — dış kabuk + 0.25m iç boşluk duvarı + parlayan üst/alt halkalar
        if (shape_id == 5u) {
            float rx = max(he.x, 0.03125);
            float rz = max(he.z, 0.03125);
            float irx = max(rx - 0.25, 0.0);
            float irz = max(rz - 0.25, 0.0);
            bool has_hole = (irx > 0.03125 && irz > 0.03125);
            vec3 ro = -b_center;
            vec2 o2 = vec2(ro.x / rx, ro.z / rz);
            vec2 d2 = vec2(rd.x / rx, rd.z / rz);
            float qa = dot(d2, d2);
            float qb = dot(o2, d2);
            float qc = dot(o2, o2) - 1.0;
            float t_cyl_lo = -1e9;
            float t_cyl_hi = 1e9;
            if (qa > 1e-8) {
                float disc = qb * qb - qa * qc;
                if (disc < 0.0) discard;
                float sq = sqrt(disc);
                t_cyl_lo = (-qb - sq) / qa;
                t_cyl_hi = (-qb + sq) / qa;
            } else if (qc > 0.0) {
                discard;
            }
            float srd_y = abs(rd.y) < 1e-6 ? (rd.y >= 0.0 ? 1e-6 : -1e-6) : rd.y;
            float ty0 = (b_center.y - he.y) / srd_y;
            float ty1 = (b_center.y + he.y) / srd_y;
            float ty_lo = min(ty0, ty1);
            float ty_hi = max(ty0, ty1);
            float t_enter = max(t_cyl_lo, ty_lo);
            float t_exit = min(t_cyl_hi, ty_hi);
            if (t_exit > max(t_enter, 0.05)) {
                float t_front = max(t_enter, 0.0);
                vec3 pf = rd * t_front - b_center;
                vec3 pb = rd * t_exit - b_center;
                float rim_w = clamp(min(he.y, min(rx, rz)) * 0.16, 0.035, 0.09);
                float rf_norm = length(vec2(pf.x / rx, pf.z / rz));
                float rb_norm = length(vec2(pb.x / rx, pb.z / rz));
                bool on_cap_f = abs(abs(pf.y) - he.y) < 0.015;
                float irf_norm = has_hole ? length(vec2(pf.x / irx, pf.z / irz)) : 2.0;

                float rim_front = on_cap_f
                    ? (1.0 - smoothstep(rim_w * 0.35, rim_w, max(0.0, 1.0 - rf_norm) * min(rx, rz)))
                    : (1.0 - smoothstep(rim_w * 0.35, rim_w, he.y - abs(pf.y)));
                float back_dy = he.y - abs(pb.y);
                float back_dr = max(0.0, 1.0 - rb_norm) * min(rx, rz);
                float rim_back = (1.0 - smoothstep(rim_w * 0.4, rim_w * 1.1, max(back_dy, back_dr))) * 0.36;

                // İç boşluk silindiri kesişimi (varsa)
                float inner_rim = 0.0;
                float inner_grid = 0.0;
                float inner_fresnel = 0.0;
                bool in_hole_cap = has_hole && on_cap_f && (irf_norm < 0.99);
                float t_depth = t_front;
                if (has_hole) {
                    vec2 io2 = vec2(ro.x / irx, ro.z / irz);
                    vec2 id2 = vec2(rd.x / irx, rd.z / irz);
                    float iqa = dot(id2, id2);
                    float iqb = dot(io2, id2);
                    float iqc = dot(io2, io2) - 1.0;
                    float ti_lo = -1e9;
                    float ti_hi = 1e9;
                    bool ihit = true;
                    if (iqa > 1e-8) {
                        float idisc = iqb * iqb - iqa * iqc;
                        if (idisc < 0.0) {
                            ihit = false;
                        } else {
                            float isq = sqrt(idisc);
                            ti_lo = (-iqb - isq) / iqa;
                            ti_hi = (-iqb + isq) / iqa;
                        }
                    } else if (iqc > 0.0) {
                        ihit = false;
                    }
                    if (ihit) {
                        float ti_enter = max(ti_lo, ty_lo);
                        float ti_exit = min(ti_hi, ty_hi);
                        if (ti_exit > max(ti_enter, 0.05)) {
                            vec3 ip_f = rd * max(ti_enter, 0.0) - b_center;
                            vec3 ip_b = rd * ti_exit - b_center;
                            float i_rad_edge = abs(1.0 - irf_norm) * min(irx, irz);
                            float cap_in_rim = on_cap_f ? (1.0 - smoothstep(rim_w * 0.30, rim_w * 0.85, i_rad_edge)) : 0.0;
                            float if_dy = he.y - abs(ip_f.y);
                            float ib_dy = he.y - abs(ip_b.y);
                            float i_rim_f = (abs(abs(ip_f.y) - he.y) >= 0.015) ? (1.0 - smoothstep(rim_w * 0.30, rim_w * 0.90, if_dy)) : 0.0;
                            float i_rim_b = (abs(abs(ip_b.y) - he.y) >= 0.015) ? (1.0 - smoothstep(rim_w * 0.35, rim_w * 1.00, ib_dy)) : 0.0;
                            inner_rim = max(cap_in_rim, max(i_rim_f * 0.85, i_rim_b * 0.65));

                            bool hit_in_wall_b = (abs(abs(ip_b.y) - he.y) >= 0.015);
                            if (in_hole_cap) {
                                if (hit_in_wall_b) {
                                    t_depth = ti_exit;
                                    float iang = atan(ip_b.z / irz, ip_b.x / irx);
                                    float icirc = 6.2831853 * 0.5 * (irx + irz);
                                    vec2 ig = abs(fract(vec2((iang / 6.2831853 + 0.5) * icirc / 0.25, (ip_b.y + he.y) / 0.25) - 0.5) - 0.5);
                                    inner_grid = 1.0 - smoothstep(0.035, 0.085, min(ig.x, ig.y));
                                    vec3 inc = normalize(vec3(ip_b.x / (irx * irx), 0.0, ip_b.z / (irz * irz)));
                                    inner_fresnel = pow(1.0 - clamp(abs(dot(inc, -rd)), 0.0, 1.0), 1.8) * 0.75;
                                } else {
                                    // Işın delikten düz geçti: yalnız üst/alt iç halkaları parlat.
                                    if (inner_rim < 0.03 && rim_back < 0.03) discard;
                                    t_depth = t_exit;
                                }
                            } else {
                                // Dış duvarın arkasından görünen iç boşluk duvarı
                                float ti_show = (abs(abs(ip_f.y) - he.y) >= 0.015) ? max(ti_enter, 0.0) : ti_exit;
                                vec3 ip_s = rd * ti_show - b_center;
                                float iang = atan(ip_s.z / irz, ip_s.x / irx);
                                float icirc = 6.2831853 * 0.5 * (irx + irz);
                                vec2 ig = abs(fract(vec2((iang / 6.2831853 + 0.5) * icirc / 0.25, (ip_s.y + he.y) / 0.25) - 0.5) - 0.5);
                                inner_grid = (1.0 - smoothstep(0.035, 0.085, min(ig.x, ig.y))) * 0.48;
                            }
                        }
                    }
                }

                float vox_grid = 0.0;
                float fresnel = inner_fresnel;
                if (!in_hole_cap) {
                    if (on_cap_f) {
                        vec2 g2 = abs(fract((pf.xz + vec2(rx, rz)) / 0.25 - 0.5) - 0.5);
                        vox_grid = 1.0 - smoothstep(0.035, 0.085, min(g2.x, g2.y));
                        fresnel = max(fresnel, 0.16);
                    } else {
                        float ang = atan(pf.z / rz, pf.x / rx);
                        float circum = 6.2831853 * 0.5 * (rx + rz);
                        float u_arc = (ang / 6.2831853 + 0.5) * circum / 0.25;
                        float v_y = (pf.y + he.y) / 0.25;
                        vec2 g2 = abs(fract(vec2(u_arc, v_y) - 0.5) - 0.5);
                        vox_grid = 1.0 - smoothstep(0.035, 0.085, min(g2.x, g2.y));
                        vec3 nc = normalize(vec3(pf.x / (rx * rx), 0.0, pf.z / (rz * rz)));
                        fresnel = max(fresnel, pow(1.0 - clamp(abs(dot(nc, -rd)), 0.0, 1.0), 1.8));
                    }
                }

                float scan = 0.88 + 0.12 * sin((pf.y + b_center.y + scene.cam_pos_time.y) * 14.0 - t_anim * 4.5);
                float wire = max(max(rim_front, rim_back), inner_rim);
                float grid = max(vox_grid, inner_grid);
                vec3 col_hc = mix(fill_c, edge_c, clamp(max(wire, max(grid * 0.74, fresnel * 0.65)), 0.0, 1.0));
                float base_fill = in_hole_cap ? 0.04 : 0.06;
                float alpha_hc = (base_fill + grid * 0.24 + wire * 0.68 + fresnel * 0.26) * preview_vis * scan * depth_vis(t_depth, scene_dist);
                out_color = vec4(col_hc, clamp(alpha_hc, 0.0, 0.86));
                return;
            }
            discard;
        }

        // 2c) KONİ (shape_id == 6) — tabandan (b_min.y) tepeye (b_max.y) daralan eliptik/dairesel koni + taban halkası & ızgara
        if (shape_id == 6u) {
            float rx = max(he.x, 0.03125);
            float rz = max(he.z, 0.03125);
            float h = max(2.0 * he.y, 0.0625);
            vec3 ro = -b_center;
            // Normalize uzay: tepe (0, 0, 0), taban y = -1 ve x^2 + z^2 <= 1.
            vec3 o = vec3(ro.x / rx, (ro.y - he.y) / h, ro.z / rz);
            vec3 d = vec3(rd.x / rx, rd.y / h, rd.z / rz);
            float qa = d.x * d.x + d.z * d.z - d.y * d.y;
            float qb = o.x * d.x + o.z * d.z - o.y * d.y;
            float qc = o.x * o.x + o.z * o.z - o.y * o.y;

            float t_min = 1e9;
            float t_max = -1e9;
            bool on_base_min = false;
            int hits = 0;

            if (abs(qa) > 1e-8) {
                float disc = qb * qb - qa * qc;
                if (disc >= 0.0) {
                    float sq = sqrt(disc);
                    float r0 = (-qb - sq) / qa;
                    float r1 = (-qb + sq) / qa;
                    float y0 = o.y + d.y * r0;
                    if (r0 > 0.05 && y0 >= -1.0005 && y0 <= 0.0005) {
                        t_min = min(t_min, r0);
                        t_max = max(t_max, r0);
                        hits++;
                    }
                    float y1 = o.y + d.y * r1;
                    if (r1 > 0.05 && y1 >= -1.0005 && y1 <= 0.0005) {
                        t_min = min(t_min, r1);
                        t_max = max(t_max, r1);
                        hits++;
                    }
                }
            } else if (abs(qb) > 1e-8) {
                float r0 = -qc / (2.0 * qb);
                float y0 = o.y + d.y * r0;
                if (r0 > 0.05 && y0 >= -1.0005 && y0 <= 0.0005) {
                    t_min = min(t_min, r0);
                    t_max = max(t_max, r0);
                    hits++;
                }
            }

            if (abs(d.y) > 1e-6) {
                float tb = (-1.0 - o.y) / d.y;
                if (tb > 0.05) {
                    float bx = o.x + d.x * tb;
                    float bz = o.z + d.z * tb;
                    if (bx * bx + bz * bz <= 1.001) {
                        if (tb < t_min) {
                            t_min = tb;
                            on_base_min = true;
                        }
                        t_max = max(t_max, tb);
                        hits++;
                    }
                }
            }

            if (hits > 0 && t_min < 1e8) {
                float t_front = max(t_min, 0.0);
                vec3 pf = rd * t_front - b_center;
                vec3 pb = rd * t_max - b_center;
                float rim_w = clamp(min(he.y, min(rx, rz)) * 0.16, 0.035, 0.09);
                float rf_norm = length(vec2(pf.x / rx, pf.z / rz));
                float rb_norm = length(vec2(pb.x / rx, pb.z / rz));

                float rim_front = on_base_min
                    ? (1.0 - smoothstep(rim_w * 0.35, rim_w, max(0.0, 1.0 - rf_norm) * min(rx, rz)))
                    : (1.0 - smoothstep(rim_w * 0.35, rim_w, pf.y + he.y));
                float apex_glow = on_base_min ? 0.0 : (1.0 - smoothstep(0.0, rim_w * 1.4, he.y - pf.y)) * 0.72;
                float back_dy = pb.y + he.y;
                float back_dr = max(0.0, 1.0 - rb_norm) * min(rx, rz);
                float rim_back = (hits > 1)
                    ? (1.0 - smoothstep(rim_w * 0.4, rim_w * 1.1, max(back_dy, back_dr))) * 0.36
                    : 0.0;

                float cone_grid = 0.0;
                float fresnel = 0.0;
                if (on_base_min) {
                    vec2 g2 = abs(fract((pf.xz + vec2(rx, rz)) / 0.25 - 0.5) - 0.5);
                    cone_grid = 1.0 - smoothstep(0.035, 0.085, min(g2.x, g2.y));
                    fresnel = 0.15;
                } else {
                    float ang = atan(pf.z / rz, pf.x / rx);
                    float n_seg = clamp(round(6.2831853 * 0.5 * (rx + rz) / 0.25), 8.0, 32.0);
                    float u_meridian = (ang / 6.2831853 + 0.5) * n_seg;
                    float v_y = (pf.y + he.y) / 0.25;
                    vec2 g2 = abs(fract(vec2(u_meridian, v_y) - 0.5) - 0.5);
                    float g_h = 1.0 - smoothstep(0.035, 0.085, g2.y);
                    // Tepeye yaklaşırken meridyen çizgilerini yumuşat ki merkezde gürültülü yoğunlaşma olmasın.
                    float h_frac = clamp((he.y - pf.y) / h, 0.0, 1.0);
                    float g_v = (1.0 - smoothstep(0.035, 0.085, g2.x)) * smoothstep(0.06, 0.24, h_frac);
                    cone_grid = max(g_h, g_v * 0.85);
                    vec3 nc = normalize(vec3(pf.x / (rx * rx), (he.y - pf.y) / (h * h), pf.z / (rz * rz)));
                    fresnel = pow(1.0 - clamp(abs(dot(nc, -rd)), 0.0, 1.0), 1.8);
                }

                float scan = 0.88 + 0.12 * sin((pf.y + b_center.y + scene.cam_pos_time.y) * 14.0 - t_anim * 4.5);
                float wire = max(max(rim_front, rim_back), apex_glow);
                vec3 col_co = mix(fill_c, edge_c, clamp(max(wire, max(cone_grid * 0.74, fresnel * 0.65)), 0.0, 1.0));
                float alpha_co = (0.06 + cone_grid * 0.24 + wire * 0.68 + fresnel * 0.26) * preview_vis * scan * depth_vis(t_front, scene_dist);
                out_color = vec4(col_co, clamp(alpha_co, 0.0, 0.86));
                return;
            }
            discard;
        }

        vec3 b_min = b_center - he;
        vec3 b_max = b_center + he;

        vec3 safe_rd = vec3(
            abs(rd.x) < 1e-6 ? (rd.x >= 0.0 ? 1e-6 : -1e-6) : rd.x,
            abs(rd.y) < 1e-6 ? (rd.y >= 0.0 ? 1e-6 : -1e-6) : rd.y,
            abs(rd.z) < 1e-6 ? (rd.z >= 0.0 ? 1e-6 : -1e-6) : rd.z
        );
        vec3 inv_rd = 1.0 / safe_rd;
        vec3 t0 = b_min * inv_rd;
        vec3 t1 = b_max * inv_rd;
        vec3 t_lo = min(t0, t1);
        vec3 t_hi = max(t0, t1);
        float t_enter = max(max(t_lo.x, t_lo.y), t_lo.z);
        float t_exit = min(min(t_hi.x, t_hi.y), t_hi.z);

        // 3) RAMPA (shape_id == 3) — AABB'yi eğimli düzlemle analitik olarak kes
        if (shape_id == 3u && t_exit > max(t_enter, 0.05)) {
            vec3 sz = max(b_max - b_min, vec3(0.0625));
            // Normalleştirilmiş u=(p-b_min)/sz için:
            // !ramp_inv: u.y - u_dir <= 0;  ramp_inv: (1 - u_dir) - u.y <= 0
            // Yani düzlem: dot(np, p - b_min) + dp <= 0
            vec3 np = vec3(0.0);
            float dp = 0.0;
            if (!ramp_inv) {
                np.y = 1.0 / sz.y;
                if (ramp_yaw == 0u) { np.x = -1.0 / sz.x; dp = 0.0; }
                else if (ramp_yaw == 1u) { np.x = 1.0 / sz.x; dp = -1.0; }
                else if (ramp_yaw == 2u) { np.z = -1.0 / sz.z; dp = 0.0; }
                else { np.z = 1.0 / sz.z; dp = -1.0; }
            } else {
                np.y = -1.0 / sz.y;
                if (ramp_yaw == 0u) { np.x = -1.0 / sz.x; dp = 1.0; }
                else if (ramp_yaw == 1u) { np.x = 1.0 / sz.x; dp = 0.0; }
                else if (ramp_yaw == 2u) { np.z = -1.0 / sz.z; dp = 1.0; }
                else { np.z = 1.0 / sz.z; dp = 0.0; }
            }
            float f0 = dot(np, -b_min) + dp;
            float fd = dot(np, rd);
            bool hit_slope_front = false;
            if (abs(fd) < 1e-7) {
                if (f0 > 0.0) discard;
            } else {
                float t_plane = -f0 / fd;
                if (fd > 0.0) {
                    t_exit = min(t_exit, t_plane);
                } else {
                    if (t_plane > t_enter) {
                        t_enter = t_plane;
                        hit_slope_front = true;
                    }
                }
            }
            if (t_exit > max(t_enter, 0.05)) {
                float t_front = max(t_enter, 0.0);
                vec3 pf = rd * t_front;
                vec3 lp = pf - b_min;
                vec3 d_box = min(lp, max(b_max - pf, vec3(0.0)));
                float d_slope = abs(dot(np, lp) + dp) / max(length(np), 1e-5);
                float edge_w = is_highlight_state ? 0.052 : 0.042;
                float e_box = min(max(d_box.x, d_box.y), min(max(d_box.y, d_box.z), max(d_box.x, d_box.z)));
                float e_slp = max(d_slope, min(d_box.x, min(d_box.y, d_box.z)));
                float wire_r = 1.0 - smoothstep(edge_w * 0.4, edge_w, min(e_box, e_slp));
                // Rampa eğiminde 0.25m basamaklı ızgara
                vec2 uv_r = hit_slope_front
                    ? ((ramp_yaw < 2u) ? vec2(lp.x, lp.z) : vec2(lp.z, lp.x)) / 0.25
                    : ((d_box.x <= d_box.y && d_box.x <= d_box.z) ? vec2(lp.y, lp.z)
                        : ((d_box.y <= d_box.z) ? vec2(lp.x, lp.z) : vec2(lp.x, lp.y))) / 0.25;
                vec2 fr = abs(fract(uv_r - 0.5) - 0.5);
                float grid_r = 1.0 - smoothstep(0.035, 0.085, min(fr.x, fr.y));
                float slope_boost = hit_slope_front ? 0.14 : 0.0;
                float scan = 0.88 + 0.12 * sin((pf.y + scene.cam_pos_time.y) * 14.0 - t_anim * 4.5);
                vec3 col_r = mix(fill_c, edge_c, clamp(max(wire_r, grid_r * 0.82 + slope_boost), 0.0, 1.0));
                float alpha_r = (0.07 + slope_boost * 0.45 + grid_r * 0.28 + wire_r * 0.62) * preview_vis * scan * depth_vis(t_front, scene_dist);
                out_color = vec4(col_r, clamp(alpha_r, 0.0, 0.85));
                return;
            }
            discard;
        }

        // 4) KUTU (shape_id == 0) ve BOŞ KUTU (shape_id == 2) + MC outline fallback
        if (t_exit > max(t_enter, 0.05)) {
            float min_he = min(he.x, min(he.y, he.z));
            float edge_w = is_mc_outline
                ? clamp(min_he * 0.07, 0.008, 0.018)
                : (is_highlight_state ? 0.050 : 0.040);
            vec3 p_front = abs(rd * max(t_enter, 0.0) - b_center);
            vec3 d_front = max(he - p_front, vec3(0.0));
            float f_e1 = min(max(d_front.x, d_front.y), min(max(d_front.y, d_front.z), max(d_front.x, d_front.z)));
            float wire_front = 1.0 - smoothstep(edge_w * 0.45, edge_w, f_e1);

            vec3 p_back = abs(rd * t_exit - b_center);
            vec3 d_back = max(he - p_back, vec3(0.0));
            float b_e1 = min(max(d_back.x, d_back.y), min(max(d_back.y, d_back.z), max(d_back.x, d_back.z)));
            float wire_back = (1.0 - smoothstep(edge_w * 0.45, edge_w, b_e1)) * (is_mc_outline ? 0.30 : 0.14);

            if (is_mc_outline) {
                float wire = max(wire_front, wire_back);
                if (wire > 0.04) {
                    out_color = vec4(vec3(0.96, 0.96, 0.98), clamp(wire * 0.88, 0.0, 0.88));
                    return;
                }
                discard;
            }

            // Boş Kutu (shape_id == 2): 0.25m duvar kalınlığındaki iç boşluk tel çerçevesi
            float inner_wire = 0.0;
            if (shape_id == 2u && min_he > 0.26) {
                vec3 i_he = max(he - vec3(0.25), vec3(0.03125));
                vec3 ib_min = b_center - i_he;
                vec3 ib_max = b_center + i_he;
                vec3 it0 = ib_min * inv_rd;
                vec3 it1 = ib_max * inv_rd;
                float it_enter = max(max(min(it0.x, it1.x), min(it0.y, it1.y)), min(it0.z, it1.z));
                float it_exit = min(min(max(it0.x, it1.x), max(it0.y, it1.y)), max(it0.z, it1.z));
                if (it_exit > max(it_enter, 0.05)) {
                    vec3 ip_f = abs(rd * max(it_enter, 0.0) - b_center);
                    vec3 id_f = max(i_he - ip_f, vec3(0.0));
                    float ie_f = min(max(id_f.x, id_f.y), min(max(id_f.y, id_f.z), max(id_f.x, id_f.z)));
                    vec3 ip_b = abs(rd * it_exit - b_center);
                    vec3 id_b = max(i_he - ip_b, vec3(0.0));
                    float ie_b = min(max(id_b.x, id_b.y), min(max(id_b.y, id_b.z), max(id_b.x, id_b.z)));
                    float iw_f = 1.0 - smoothstep(edge_w * 0.35, edge_w * 0.85, ie_f);
                    float iw_b = (1.0 - smoothstep(edge_w * 0.35, edge_w * 0.85, ie_b)) * 0.45;
                    inner_wire = max(iw_f, iw_b);
                }
            }

            // Yalnız dış kabuk: birebir 6.25 cm mikro-voksel ızgarası + malzeme rengi + gömülü kırmızı uyarı.
            float t_front = max(t_enter, 0.0);
            vec3 hit_front = rd * t_front;
            vec3 lp = hit_front - b_min;
            float vs = MICRO_VOX;
            float edge_px;
            float tan_a;
            float tan_b;
            if (d_front.x <= d_front.y && d_front.x <= d_front.z) {
                tan_a = d_front.y;
                tan_b = d_front.z;
                vec2 uv2 = vec2(lp.y, lp.z) / vs;
                vec2 f2 = abs(fract(uv2 - 0.5) - 0.5);
                edge_px = min(f2.x, f2.y);
            } else if (d_front.y <= d_front.z) {
                tan_a = d_front.x;
                tan_b = d_front.z;
                vec2 uv2 = vec2(lp.x, lp.z) / vs;
                vec2 f2 = abs(fract(uv2 - 0.5) - 0.5);
                edge_px = min(f2.x, f2.y);
            } else {
                tan_a = d_front.x;
                tan_b = d_front.y;
                vec2 uv2 = vec2(lp.x, lp.y) / vs;
                vec2 f2 = abs(fract(uv2 - 0.5) - 0.5);
                edge_px = min(f2.x, f2.y);
            }
            float vox_border = 1.0 - smoothstep(0.045, 0.12, edge_px);
            float corner_len = clamp(min_he * 0.30, 0.10, 0.34);
            float corner_mask = 1.0 - smoothstep(corner_len * 0.35, corner_len, max(tan_a, tan_b));
            float shell_fill = is_highlight_state ? 0.34 : 0.28;
            float grid_a = is_highlight_state ? 0.26 : 0.22;
            float wire_a = is_highlight_state ? 0.58 : 0.48;
            float edge_mix = max(max(vox_border * 0.55, wire_front * 0.85), max(corner_mask * 0.70, inner_wire * 0.85));
            vec3 col_b = mix(fill_c, edge_c, edge_mix);
            col_b = shade_buried(col_b, t_front, scene_dist, t_anim);
            float alpha = (shell_fill
                + vox_border * grid_a
                + max(wire_front * wire_a, max(wire_back, inner_wire * 0.45))
                + corner_mask * 0.18) * preview_vis * depth_vis(t_front, scene_dist);
            out_color = vec4(col_b, clamp(alpha, 0.0, 0.86));
            return;
        }
    }

    // 6. Düşük Can / Açlık / Susuzluk / Darbe Kırmızı Kenar Vinyeti (kontrol baytı: 511, 951)
    {
        uint vidx = uint(951 * 512 + 511);
        uint vbyte = (hud_data[vidx >> 2u] >> ((vidx & 3u) * 8u)) & 0xFFu;
        if (vbyte > 0u) {
            float vig_str = float(vbyte) / 255.0;
            vec2 edge_d = abs(v_uv - vec2(0.5)) * 2.0;
            float radial = length(edge_d * vec2(1.0, 1.05));
            float border = smoothstep(0.68, 1.38, radial);
            float alpha = clamp(border * vig_str * 0.58, 0.0, 0.62);
            if (alpha > 0.005) {
                out_color = vec4(0.82, 0.06, 0.04, alpha);
                return;
            }
        }
    }

    discard;
}
