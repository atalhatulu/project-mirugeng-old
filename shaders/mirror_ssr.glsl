// Gerçek 2-Seviyeli 3D DDA Voxel Ray Tracing (6.25 cm tam çözünürlük, max 4 ayna sekmesi!)
// Gözden çıkan ışın aynadan seker, ayna kutu içinde bile sonsuz yansıma koridoru oluşturur;
// 32×32×32 m brickmap dışına çıkarsa planar_refl_tex / gökyüzü ile tamamlar.
{
    if (!gl_FrontFacing) {
        discard;
    }
    vec3 rd = normalize(reflect(-view_dir, n));
    vec3 init_rd = rd;
    vec3 fallback_r = sky_gradient(rd, light_dir) * mix(0.08, 1.0, gi_sky_vis) + gi_bounce * 0.65;
    vec3 mirror_col = fallback_r;

#if defined(WATER_PASS) && WATER_PASS == 1
    vec3 mp_n = scene.mirror_plane.xyz;
    bool use_planar = (dot(mp_n, mp_n) >= 0.25) && (dot(n, normalize(mp_n)) > 0.92);
    vec3 planar_fallback = fallback_r;
    if (use_planar) {
        vec2 suv = clamp(gl_FragCoord.xy / max(vec2(textureSize(depth_tex, 0)), vec2(1.0)), vec2(0.002), vec2(0.998));
        vec4 pr = texture(planar_refl_tex, suv);
        planar_fallback = mix(fallback_r, max(pr.rgb, vec3(0.0)), clamp(pr.a, 0.0, 1.0));
    }

    float vox_m = scene.rt_origin_cell.w;
    if (vox_m > 0.01) {
        float brick_m = vox_m * 8.0; // 0.50 m
        vec3 grid_org = scene.rt_origin_cell.xyz;
        vec3 ro_w = v_world_pos + n * (vox_m * 1.5);

        vec3 accum = vec3(0.0);
        vec3 throughput = vec3(1.0);
        bool terminated = false;

        // Ayna sekme sayısı (1..4, panelden ayarlanır!)
        int max_bounces = clamp(int(round(abs(scene.shadow_params.z))), 1, 4);
        for (int bounce = 0; bounce < max_bounces; ++bounce) {
            vec3 local_ro = (ro_w - grid_org) / brick_m;
            ivec3 bc = ivec3(floor(local_ro));
            if (bc.x < 0 || bc.x >= 64 || bc.y < 0 || bc.y >= 64 || bc.z < 0 || bc.z >= 64) {
                break;
            }

            vec3 safe_rd = vec3(
                abs(rd.x) < 1e-6 ? (rd.x >= 0.0 ? 1e-6 : -1e-6) : rd.x,
                abs(rd.y) < 1e-6 ? (rd.y >= 0.0 ? 1e-6 : -1e-6) : rd.y,
                abs(rd.z) < 1e-6 ? (rd.z >= 0.0 ? 1e-6 : -1e-6) : rd.z
            );
            ivec3 step_b = ivec3(sign(safe_rd));
            vec3 inv_rd = 1.0 / safe_rd;
            vec3 t_delta_b = abs(inv_rd);
            vec3 t_max_b = ((vec3(bc) + max(vec3(step_b), vec3(0.0))) - local_ro) * inv_rd;

            bool hit = false;
            uint hit_mat = 0u;
            vec3 hit_n = -rd;
            float hit_t_b = 0.0;
            int last_axis_b = 0;

            // Kaba 0.50 m Tuğla Izgarası DDA (64x64x64 tuğla = 32x32x32 m)
            for (int bi = 0; bi < 100; ++bi) {
                if (bc.x < 0 || bc.x >= 64 || bc.y < 0 || bc.y >= 64 || bc.z < 0 || bc.z >= 64) {
                    break;
                }
                uint gval = rt_grid[(bc.z * 64 + bc.y) * 64 + bc.x];
                if (gval != 0u) {
                    if ((gval & 0x80000000u) != 0u) {
                        uint gm = gval & 0xFFu;
                        // Kendi ayna tuğlasının içindeysek veya ilk adımda kendi yüzümüze sıfır mesafeden çarpıyorsak atla
                        if (!(bi == 0 && gm == 8u)) {
                            hit = true;
                            hit_mat = gm;
                            hit_n = vec3(0.0);
                            hit_n[last_axis_b] = -float(step_b[last_axis_b]);
                            break;
                        }
                    } else {
                        // Karma tuğla (8×8×8 mikro-voksel, 6.25 cm): tuğla içi ince DDA!
                        uint pool_base = (gval - 1u) * 128u;
                        vec3 enter_b = local_ro + rd * (hit_t_b + 0.0005);
                        vec3 in_brick = clamp((enter_b - vec3(bc)) * 8.0, vec3(0.0), vec3(7.999));
                        ivec3 vc = ivec3(floor(in_brick));
                        vec3 t_max_v = ((vec3(vc) + max(vec3(step_b), vec3(0.0))) - in_brick) * inv_rd;
                        int last_axis_v = last_axis_b;
                        float hit_t_v = 0.0;

                        for (int vi = 0; vi < 24; ++vi) {
                            if (vc.x < 0 || vc.x >= 8 || vc.y < 0 || vc.y >= 8 || vc.z < 0 || vc.z >= 8) {
                                break;
                            }
                            uint lin = uint((vc.z * 8 + vc.y) * 8 + vc.x);
                            uint word = rt_pool[pool_base + (lin >> 2u)];
                            uint mat = (word >> ((lin & 3u) * 8u)) & 0xFFu;
                            if (mat != 0u) {
                                hit = true;
                                hit_mat = mat;
                                hit_t_b += hit_t_v / 8.0;
                                hit_n = vec3(0.0);
                                hit_n[last_axis_v] = -float(step_b[last_axis_v]);
                                break;
                            }
                            if (t_max_v.x < t_max_v.y) {
                                if (t_max_v.x < t_max_v.z) {
                                    hit_t_v = t_max_v.x; vc.x += step_b.x; t_max_v.x += t_delta_b.x; last_axis_v = 0;
                                } else {
                                    hit_t_v = t_max_v.z; vc.z += step_b.z; t_max_v.z += t_delta_b.z; last_axis_v = 2;
                                }
                            } else {
                                if (t_max_v.y < t_max_v.z) {
                                    hit_t_v = t_max_v.y; vc.y += step_b.y; t_max_v.y += t_delta_b.y; last_axis_v = 1;
                                } else {
                                    hit_t_v = t_max_v.z; vc.z += step_b.z; t_max_v.z += t_delta_b.z; last_axis_v = 2;
                                }
                            }
                        }
                        if (hit) {
                            break;
                        }
                    }
                }
                if (t_max_b.x < t_max_b.y) {
                    if (t_max_b.x < t_max_b.z) {
                        hit_t_b = t_max_b.x; bc.x += step_b.x; t_max_b.x += t_delta_b.x; last_axis_b = 0;
                    } else {
                        hit_t_b = t_max_b.z; bc.z += step_b.z; t_max_b.z += t_delta_b.z; last_axis_b = 2;
                    }
                } else {
                    if (t_max_b.y < t_max_b.z) {
                        hit_t_b = t_max_b.y; bc.y += step_b.y; t_max_b.y += t_delta_b.y; last_axis_b = 1;
                    } else {
                        hit_t_b = t_max_b.z; bc.z += step_b.z; t_max_b.z += t_delta_b.z; last_axis_b = 2;
                    }
                }
            }

            if (!hit) {
                break;
            }
            // Baktığımız planar aynada ilk adımda normal bir arazi bloğuna çarptıysak (ayna/ışık değilse)
            // tam çözünürlüklü planar kameranın (ağaç+çimen+bulut+gölge) görüntüsünü tercih et!
            if (use_planar && bounce == 0 && hit_mat != 8u && hit_mat != 24u) {
                break;
            }

            vec3 hit_w = ro_w + rd * (hit_t_b * brick_m);
            if (hit_mat == 8u) {
                // Başka bir AYNA bloğuna çarptı -> gerçek ışın yansımasıyla sek!
                throughput *= vec3(0.92, 0.95, 0.98);
                rd = normalize(reflect(rd, hit_n));
                ro_w = hit_w + hit_n * (vox_m * 0.65);
                continue;
            }
            if (hit_mat == 24u) {
                // ISIK KURESI: parlak HDR sıcak ışık!
                accum += throughput * vec3(3.15, 2.90, 2.35);
                terminated = true;
                break;
            }

            // Katı malzeme rengi (greedy_mesher::material_color_rgba ile birebir 1..33 tablosu!)
            vec3 mat_c = vec3(124.0, 124.0, 122.0) / 255.0;
            if      (hit_mat == 1u)  mat_c = (hit_n.y > 0.5) ? vec3(54.0, 70.0, 52.0) / 255.0 : vec3(44.0, 58.0, 44.0) / 255.0; // GRASS
            else if (hit_mat == 2u)  mat_c = vec3(70.0, 64.0, 58.0) / 255.0;   // DIRT
            else if (hit_mat == 3u)  mat_c = vec3(126.0, 126.0, 124.0) / 255.0; // STONE
            else if (hit_mat == 4u)  mat_c = vec3(82.0, 82.0, 84.0) / 255.0;   // BASALT
            else if (hit_mat == 5u)  mat_c = vec3(162.0, 150.0, 122.0) / 255.0; // SAND
            else if (hit_mat == 6u)  mat_c = vec3(74.0, 50.0, 34.0) / 255.0;   // WOOD
            else if (hit_mat == 7u)  mat_c = vec3(54.0, 68.0, 44.0) / 255.0;   // LEAVES
            else if (hit_mat == 10u) mat_c = vec3(232.0, 238.0, 246.0) / 255.0; // SNOW
            else if (hit_mat == 11u) mat_c = vec3(62.0, 78.0, 60.0) / 255.0;   // LIGHT_GRASS
            else if (hit_mat == 12u) mat_c = vec3(192.0, 54.0, 48.0) / 255.0;  // RED_FLOWER
            else if (hit_mat == 13u) mat_c = vec3(204.0, 162.0, 48.0) / 255.0; // YELLOW_FLOWER
            else if (hit_mat == 14u) mat_c = vec3(142.0, 78.0, 186.0) / 255.0; // PURPLE_FLOWER
            else if (hit_mat == 15u) mat_c = vec3(62.0, 76.0, 48.0) / 255.0;   // REED_LILY
            else if (hit_mat == 16u) mat_c = (hit_n.y > 0.5) ? vec3(48.0, 64.0, 50.0) / 255.0 : vec3(38.0, 52.0, 42.0) / 255.0; // MOSS_TURF
            else if (hit_mat == 17u) mat_c = vec3(34.0, 38.0, 44.0) / 255.0;   // VOLCANIC_SAND
            else if (hit_mat == 18u) mat_c = vec3(72.0, 74.0, 76.0) / 255.0;   // WET_GRAVEL
            else if (hit_mat == 19u) mat_c = vec3(206.0, 200.0, 188.0) / 255.0; // BIRCH_WOOD
            else if (hit_mat == 20u) mat_c = vec3(92.0, 104.0, 60.0) / 255.0;  // BIRCH_LEAVES
            else if (hit_mat == 21u) mat_c = vec3(172.0, 98.0, 32.0) / 255.0;  // AUTUMN_LEAVES
            else if (hit_mat == 22u) mat_c = vec3(74.0, 82.0, 58.0) / 255.0;   // MOSS_STONE
            else if (hit_mat == 23u) mat_c = vec3(182.0, 56.0, 48.0) / 255.0;  // MUSHROOM_CAP
            else if (hit_mat == 25u) mat_c = vec3(146.0, 134.0, 58.0) / 255.0; // SAVANNA_GRASS
            else if (hit_mat == 26u) mat_c = (hit_n.y > 0.5) ? vec3(64.0, 78.0, 54.0) / 255.0 : vec3(54.0, 66.0, 48.0) / 255.0; // TAIGA_GRASS
            else if (hit_mat == 27u) mat_c = vec3(104.0, 96.0, 74.0) / 255.0;  // TUNDRA_GROUND
            else if (hit_mat == 28u) mat_c = vec3(94.0, 114.0, 62.0) / 255.0;  // JUNGLE_GRASS
            else if (hit_mat == 29u) mat_c = vec3(162.0, 96.0, 60.0) / 255.0;  // RED_SANDSTONE
            else if (hit_mat == 30u) mat_c = vec3(58.0, 108.0, 54.0) / 255.0;  // CACTUS
            else if (hit_mat == 31u || hit_mat == 32u) mat_c = vec3(158.0, 216.0, 248.0) / 255.0; // ICE
            else if (hit_mat == 33u) mat_c = vec3(238.0, 152.0, 184.0) / 255.0; // CHERRY_LEAVES

            vec3 vcell = floor(hit_w / vox_m);
            float vh = fract(sin(dot(vcell, vec3(127.1, 311.7, 74.7))) * 43758.5453);
            vec3 alb = pow(mat_c, vec3(2.15)) * mix(0.84, 1.14, vh);
            float ndl = max(dot(hit_n, light_dir), 0.0);
            float h_amb = hit_n.y * 0.5 + 0.5;
            // planar_refl.frag ile birebir aynı ortam & güneş aydınlatması + mesafe sisi!
            vec3 r_sky_day = mix(vec3(0.30, 0.48, 0.78), vec3(0.46, 0.42, 0.54), sunset_t * 0.50);
            vec3 r_gnd_day = mix(vec3(0.15, 0.20, 0.24), vec3(0.21, 0.19, 0.22), sunset_t * 0.40);
            vec3 r_sky_amb = mix(vec3(0.018, 0.032, 0.072), r_sky_day, day_t);
            vec3 r_gnd_amb = mix(vec3(0.008, 0.012, 0.024), r_gnd_day, day_t);
            vec3 amb_c = mix(r_gnd_amb, r_sky_amb, h_amb) * mix(0.48, 0.60, day_t);
            vec3 lit_hit = alb * (amb_c * 0.85 + light_col * active_int * ndl * 0.85);
            float hit_d = length(hit_w - cam_pos);
            float fog_d_rt = scene.fog_color_density.w;
            if (fog_d_rt > 0.00001) {
                float fog_t_rt = clamp(1.0 - exp(-hit_d * fog_d_rt * 0.85), 0.0, 0.92);
                vec3 fog_lin_rt = pow(max(scene.fog_color_density.rgb, vec3(0.0)), vec3(2.15));
                lit_hit = mix(lit_hit, fog_lin_rt, fog_t_rt);
            }
            accum += throughput * lit_hit;
            terminated = true;
            break;
        }

        if (terminated) {
            mirror_col = accum;
        } else {
            // Brickmap dışına çıkıldıysa (uzak ağaçlar/dağlar/bulutlar/çimenler):
            // Baktığımız planar aynada tam çözünürlüklü planar kamerayı, diğer tüm yüzlerde ise
            // gerçek zamanlı 360° Çevre Cubemap'ini (`env_cube_tex`) kullan!
            vec3 cube_bg = max(texture(env_cube_tex, rd).rgb, vec3(0.0));
            vec3 esc_bg = (use_planar && dot(rd, init_rd) > 0.90) ? planar_fallback : cube_bg;
            mirror_col = accum + throughput * esc_bg;
        }
    } else {
        vec3 cube_bg = max(texture(env_cube_tex, init_rd).rgb, vec3(0.0));
        mirror_col = use_planar ? planar_fallback : cube_bg;
    }
#endif

    // Saf, çiziksiz, tam opak gerçek ayna
    float m_sp = ggx_spec(n, view_dir, light_dir, 0.015, 0.94) * active_int * max(shadow, 0.15);
    lit = mirror_col * vec3(0.95, 0.97, 0.99) + light_col * m_sp * 0.35;
    out_alpha = 1.0;
}
