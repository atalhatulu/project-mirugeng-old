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

layout(push_constant) uniform OverlayPush {
    vec4 mode_pad; // x: 0.0 = sky pass, 1.0 = hud+crosshair pass
    uvec4 cascade_pad;
} pc;

layout(location = 0) out vec4 out_color;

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

    // Not: mode = 3.0 oyma önizlemesi artık havada yüzen küre yerine doğrudan `voxel_mesh.frag` ve `flora.frag`
    // içinde kırılacak gerçek 12.5 cm voksel kutularının yüzeyi üzerine çizilir!

    // 3B önizlemeler (şeffaf voksel parçaları) yalnız İNŞA modu içindir:
    // 1.0=inşa tek kutu, 1.25=inşa küresi, 1.5=sağ tık çek-doldur, 1.75/1.92=LIMIT/stok yetersiz.
    // Kırma modu (w=3.0/4.0) artık 3B debug şekli çizmez; kırılacak alan gerçek voksel
    // yüzeylerinde ince voxel outline olarak gösterilir (voxel_mesh.frag / flora.frag).
    if (scene.brush_sphere.w > 0.01 && scene.brush_sphere.w < 2.5) {
        vec2 ndc = v_uv * 2.0 - 1.0;
        vec4 p_far = scene.inv_view_proj * vec4(ndc, 0.5, 1.0);
        vec3 rd = normalize(p_far.xyz / p_far.w);
        vec3 b_center = scene.brush_sphere.xyz;
        float bm = scene.brush_sphere.w;
        bool is_destroy_preview = (bm > 2.75);
        bool is_invalid_sphere = (bm > 1.88 && bm < 1.99);
        bool is_build_sphere = (bm > 1.15 && bm < 1.40);
        bool is_sphere_preview = is_build_sphere || is_invalid_sphere || (is_destroy_preview && bm > 3.5);
        bool is_mc_outline = (bm > 2.25 && bm < 2.75);
        bool is_drag_preview = (!is_mc_outline && !is_destroy_preview && bm > 1.40 && bm < 1.60);
        bool is_break_box = (!is_mc_outline && !is_destroy_preview && !is_invalid_sphere && bm > 1.70 && bm < 2.25);
        bool is_invalid_build = is_break_box || is_invalid_sphere;
        vec3 he = max(scene.point_light_meta.yzw, vec3(0.03125));
        // Sabit, sakin önizleme: yanıp sönme yok (inşayı engellemez).
        float preview_vis = 0.58;
        vec3 fill_c = is_destroy_preview
            ? vec3(1.0, 0.45, 0.14)
            : (is_invalid_build
                ? vec3(0.96, 0.24, 0.18)
                : (is_drag_preview ? vec3(1.0, 0.68, 0.16) : vec3(0.18, 0.82, 1.0)));
        vec3 edge_c = is_destroy_preview
            ? vec3(1.0, 0.88, 0.55)
            : (is_invalid_build
                ? vec3(1.0, 0.55, 0.38)
                : (is_drag_preview ? vec3(1.0, 0.94, 0.55) : vec3(0.80, 0.98, 1.0)));

        if (is_sphere_preview) {
            // 3B voksel parçalarından şeffaf küre: ışın gerçek voksel hücrelerinde yürür.
            float r = he.x;
            float b_dot = dot(b_center, rd);
            vec3 closest = rd * max(b_dot, 0.0) - b_center;
            float d2 = dot(closest, closest);
            if (b_dot > 0.05 && d2 <= r * r) {
                float th = sqrt(max(r * r - d2, 0.0));
                float t_enter = max(b_dot - th, 0.05);
                float t_exit = b_dot + th;
                float vs = clamp(r * 0.22, 0.125, 0.5);
                vs = min(vs, max(r * 0.65, 0.0625));
                float step_t = max(vs * 0.35, 0.01);
                bool hit = false;
                vec3 q = vec3(0.0);
                vec3 cell_id = vec3(0.0);
                vec3 cell_c = vec3(0.0);
                float t = t_enter;
                for (int i = 0; i < 96; ++i) {
                    if (t > t_exit) break;
                    q = rd * t - b_center;
                    cell_id = floor(q / vs);
                    cell_c = (cell_id + 0.5) * vs;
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
                    vec3 hp = rd * tc - cube_min;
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
                    float border = 1.0 - smoothstep(0.055, 0.15, edge);
                    float light = 0.82 + 0.18 * clamp(dot(nrm, normalize(vec3(0.35, 0.75, 0.55))), 0.0, 1.0);
                    vec3 col_s = mix(fill_c * light, edge_c, border);
                    float alpha_s = (0.10 + border * 0.50) * preview_vis;
                    out_color = vec4(col_s, clamp(alpha_s, 0.0, 0.82));
                    return;
                }
                discard;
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

        if (t_exit > max(t_enter, 0.05)) {
            float min_he = min(he.x, min(he.y, he.z));
            float edge_w = is_mc_outline
                ? clamp(min_he * 0.07, 0.008, 0.018)
                : ((is_drag_preview || is_destroy_preview) ? 0.050 : 0.040);
            vec3 p_front = abs(rd * max(t_enter, 0.0) - b_center);
            vec3 d_front = max(he - p_front, vec3(0.0));
            float f_e1 = min(max(d_front.x, d_front.y), min(max(d_front.y, d_front.z), max(d_front.x, d_front.z)));
            float wire_front = 1.0 - smoothstep(edge_w * 0.45, edge_w, f_e1);

            vec3 p_back = abs(rd * t_exit - b_center);
            vec3 d_back = max(he - p_back, vec3(0.0));
            float b_e1 = min(max(d_back.x, d_back.y), min(max(d_back.y, d_back.z), max(d_back.x, d_back.z)));
            float wire_back = (1.0 - smoothstep(edge_w * 0.45, edge_w, b_e1)) * (is_mc_outline ? 0.30 : 0.10);

            if (is_mc_outline) {
                float wire = max(wire_front, wire_back);
                if (wire > 0.04) {
                    out_color = vec4(vec3(0.06, 0.07, 0.09), clamp(wire * 0.85, 0.0, 0.85));
                    return;
                }
                discard;
            }

            // Yalnız dış kabuk: ön yüzeyde ince voksel ızgarası + kalın dış hat + köşe braketleri.
            float t_front = max(t_enter, 0.0);
            vec3 lp = rd * t_front - b_min;
            // Sabit dünya ölçekli önizleme ızgarası: kutu büyüse de hücreler büyümez.
            const float PREVIEW_GRID_M = 0.25;
            float vs = PREVIEW_GRID_M;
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
            float vox_border = 1.0 - smoothstep(0.035, 0.085, edge_px);
            float corner_len = clamp(min_he * 0.30, 0.10, 0.34);
            float corner_mask = 1.0 - smoothstep(corner_len * 0.35, corner_len, max(tan_a, tan_b));
            // Dış kabuk hissi: iç dolgu düşük, dış hat/köşeler belirgin.
            float shell_fill = is_drag_preview ? 0.070 : 0.050;
            float grid_a = is_drag_preview ? 0.34 : 0.26;
            float wire_a = is_drag_preview ? 0.62 : 0.52;
            vec3 col_b = mix(fill_c, edge_c, max(max(vox_border * 0.85, wire_front), corner_mask));
            float alpha = (shell_fill
                + vox_border * grid_a
                + max(wire_front * wire_a, wire_back)
                + corner_mask * 0.20) * preview_vis;
            out_color = vec4(col_b, clamp(alpha, 0.0, 0.82));
            return;
        }
    }

    discard;
}
