// Su yüzeyi ve şelale gölgelendirme bloğu (voxel_mesh.frag WATER_PASS=1 tarafından eklenir)
        bool is_waterfall = abs(n.y) < 0.45;
        vec2 wp = v_world_pos.xz;
        vec2 wind_v = scene.wind_params.xy;
        float wind_spd = length(wind_v);
        vec2 wind_dir = (wind_spd > 0.05) ? (wind_v / wind_spd) : vec2(0.92, 0.39);
        vec2 wind_perp = vec2(-wind_dir.y, wind_dir.x);

        if (is_waterfall) {
            // Dikey şelale yüzeyi: hızlı aşağı akan çok katmanlı beyaz köpük şeritleri + üst dudak / alt sıçrama sisi
            float wf_u = (abs(n.x) > 0.5) ? v_world_pos.z : v_world_pos.x;
            float wf_y = v_world_pos.y;
            float wf_sway = sin(wf_y * 0.42 + time * 2.6) * 0.28;

            float st1 = noise2(vec2(wf_u * 1.35 + wf_sway * 0.5, wf_y * 0.26 + time * 4.4));
            float st2 = noise2(vec2(wf_u * 3.20 - wf_sway, wf_y * 0.54 + time * 8.2));
            float st3 = noise2(vec2(wf_u * 7.40 + wf_sway * 0.6, wf_y * 1.18 + time * 12.6));
            float wf_streaks = st1 * 0.44 + st2 * 0.36 + st3 * 0.20;
            float cascade_foam = smoothstep(0.34, 0.78, wf_streaks);

            // Alt havuza çarpma (plunge) ve kenar/üst dudak türbülansı
            float ao_plunge = clamp((0.96 - v_ao) * 2.8, 0.0, 1.0);
            float sea_plunge = 1.0 - smoothstep(63.8, 67.8, wf_y);
            float plunge_turb = noise2(vec2(wf_u * 2.4, wf_y * 1.6 + time * 5.8)) * 0.65
                              + noise2(vec2(wf_u * 5.8 - time * 1.2, wf_y * 3.4 + time * 9.5)) * 0.35;
            float plunge_mist = clamp(max(ao_plunge * 0.92, sea_plunge * 0.88) * (0.65 + 0.65 * plunge_turb), 0.0, 1.0);
            float lip_froth = smoothstep(0.56, 0.88, st2 * 0.55 + st3 * 0.45) * 0.55;
            float wf_foam = clamp(cascade_foam * 0.82 + plunge_mist * 0.85 + lip_froth * 0.35, 0.0, 1.0);

            // Akan su yüzeyi için dinamik normal dalgalanması (güneş pırıltısı + Fresnel)
            vec3 wf_tan = (abs(n.x) > 0.5) ? vec3(0.0, 0.0, 1.0) : vec3(1.0, 0.0, 0.0);
            float rip_u = (st2 - 0.5) * 0.24 + (st3 - 0.5) * 0.14;
            float rip_v = (st1 - 0.5) * 0.18;
            vec3 wn_wf = normalize(n + wf_tan * rip_u + vec3(0.0, rip_v, 0.0));

            float ndotv_wf = max(dot(wn_wf, view_dir), 0.0);
            float fresnel_wf = 0.04 + 0.96 * pow(1.0 - ndotv_wf, 4.5);
            vec3 refl_wf = sky_gradient(reflect(-view_dir, wn_wf), light_dir) * mix(0.45, 0.88, day_t);

            vec3 wf_core = mix(vec3(0.012, 0.055, 0.075), vec3(0.065, 0.46, 0.49), day_t);
            vec3 wf_foam_col = mix(vec3(0.16, 0.22, 0.34), vec3(0.98, 0.99, 1.00), day_t);
            float wf_light = 0.46 + 0.54 * shadow * (0.45 + 0.55 * max(dot(wn_wf, light_dir), 0.0));

            // Arkadan güneş alan şelale sis/köpük parıltısı (SSS)
            float wf_sss = pow(max(dot(-view_dir, light_dir), 0.0), 3.0) * shadow * active_int;
            vec3 wf_glow = mix(vec3(0.04, 0.14, 0.18), vec3(0.55, 0.92, 0.96), day_t) * wf_sss * (0.28 + 0.45 * plunge_mist);

            vec3 half_wf = normalize(light_dir + view_dir);
            float wf_spec = pow(max(dot(wn_wf, half_wf), 0.0), 140.0) * active_int * shadow * 1.15;

            vec3 wf_lit = mix(wf_core, refl_wf, fresnel_wf * 0.42) * wf_light;
            wf_lit = mix(wf_lit, wf_foam_col * (0.58 + 0.42 * shadow), wf_foam * 0.88);
            wf_lit += light_col * wf_spec * (1.0 - wf_foam * 0.55) + wf_glow;

            lit = wf_lit;
            out_alpha = clamp(0.74 + wf_foam * 0.24, 0.74, 0.98);
        } else {
            // Yatay su yüzeyi: okyanus / göl + yükseltilmiş akan nehirler (> 64.5 m)
            float river_t = smoothstep(64.5, 65.5, v_world_pos.y);
            float high_lake_t = smoothstep(66.0, 82.0, v_world_pos.y);

            // Sakin, yönsüz (izotropik) su yüzeyi dalgacıkları (paralel sinüs çizgileri yok!)
            float wave_amp = clamp(0.60 + wind_spd * 0.08, 0.60, 1.35);
            float dist_norm_damp = 1.0 - smoothstep(40.0, 220.0, dist) * 0.84;
            vec2 w_drift = wind_dir * (time * (0.28 + wind_spd * 0.10));
            vec2 wn_uv1 = wp * 0.55 - w_drift * 0.45;
            vec2 wn_uv2 = wp * 1.85 + vec2(w_drift.y, -w_drift.x) * 0.35;
            float n_a = noise2(wn_uv1);
            float n_b = noise2(wn_uv2);
            vec2 grad_a = vec2(
                noise2(wn_uv1 + vec2(0.22, 0.0)) - n_a,
                noise2(wn_uv1 + vec2(0.0, 0.22)) - n_a
            ) * (0.042 * wave_amp);
            vec2 grad_b = vec2(
                noise2(wn_uv2 + vec2(0.18, 0.0)) - n_b,
                noise2(wn_uv2 + vec2(0.0, 0.18)) - n_b
            ) * (0.032 * detail_near * wave_amp);
            float w1 = (n_a - 0.5) * 0.025;
            float w2 = (n_b - 0.5) * 0.015;
            vec2 w6_grad = grad_a + grad_b;

            // Yükseltilmiş akan nehirler için hafif organik akıntı dokusu
            float flow_ang = noise2(wp * 0.012) * 6.2831853;
            vec2 flow_dir = normalize(mix(wind_dir, vec2(cos(flow_ang), sin(flow_ang)), 0.75));
            vec2 flow_perp = vec2(-flow_dir.y, flow_dir.x);
            vec2 f_uv = vec2(dot(wp, flow_dir), dot(wp, flow_perp));
            float r_rip2 = (noise2(vec2(f_uv.x * 1.4 - time * 2.2, f_uv.y * 3.2)) - 0.5) * 0.024;
            vec2 river_grad = flow_perp * r_rip2 * river_t;

            float rain_i = scene.weather_params.x;
            vec2 ripple_grad = vec2(0.0);
            float ripple_foam = 0.0;
            if (rain_i > 0.02 && dist < 85.0) {
                float fade_r = 1.0 - smoothstep(35.0, 85.0, dist);
                for (int ri = 0; ri < 2; ri++) {
                    float sc = (ri == 0) ? 1.85 : 3.2;
                    vec2 rp = wp * sc + vec2(float(ri) * 13.7, float(ri) * 7.3);
                    vec2 cell = floor(rp);
                    vec2 f = fract(rp) - 0.5;
                    float rnd = hash21(cell);
                    float t_drop = fract(time * (1.6 + rnd * 0.9) + rnd * 6.28);
                    vec2 center = (vec2(hash21(cell + 19.3), hash21(cell + 47.1)) - 0.5) * 0.55;
                    vec2 d = f - center;
                    float r_len = length(d);
                    float ring = sin((r_len - t_drop * 0.45) * 42.0) * exp(-r_len * 7.0) * (1.0 - t_drop);
                    vec2 dir2 = r_len > 0.001 ? (d / r_len) : vec2(0.0);
                    ripple_grad += dir2 * ring * 0.095 * rain_i * fade_r;
                    ripple_foam += max(ring, 0.0) * rain_i * fade_r * 0.18;
                }
            }

            vec2 w_grad = w6_grad * dist_norm_damp + river_grad + ripple_grad;
            vec3 wn = normalize(vec3(w_grad.x, 1.0, w_grad.y));
            n = wn;

            // Schlick Fresnel (su F0 = 0.02) + doğal bakış açılarında belirgin gökyüzü & orman yansıması
            float ndotv = max(dot(wn, view_dir), 0.0);
            float fresnel = 0.02 + 0.98 * pow(1.0 - ndotv, 5.0);
            float refl_curve = clamp(0.08 + 0.90 * pow(1.0 - ndotv, 4.2), 0.08, 0.94);
            vec3 refl_dir = reflect(-view_dir, wn);
            vec3 refl_col = sky_gradient(refl_dir, light_dir) * mix(0.65, 0.96, day_t);

            // Gökyüzündeki bulut katmanı (volumetric_clouds.frag) ile birebir hız/ölçek/kapalılıkta su yansıması
            if (refl_dir.y > 0.02 && scene.cloud_params.x > 0.5) {
                float r_mid_y = max(0.5 * (scene.cloud_params.y + scene.cloud_params.z), v_world_pos.y + 80.0);
                float t_rc = max(r_mid_y - v_world_pos.y, 120.0) / max(refl_dir.y, 0.06);
                const vec2 r_wind = vec2(22.0, 10.0);
                vec2 r_xz = v_world_pos.xz + refl_dir.xz * t_rc + r_wind * time;
                vec2 rw = vec2(
                    noise2(r_xz * 0.00145 + vec2(5.2, -3.7)) - 0.5,
                    noise2(r_xz * 0.00145 + vec2(-8.1, 6.4)) - 0.5
                ) * 145.0;
                vec2 rp_c = r_xz + rw;
                float r_macro = noise2(rp_c * 0.00195) * 0.54
                              + noise2(rp_c * 0.00440 + vec2(17.3, -9.1)) * 0.30
                              + noise2(rp_c * 0.00960 + vec2(-5.4, 23.7)) * 0.16;
                float r_overcast = clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0);
                float r_cov = clamp(scene.cloud_params.w + r_overcast * 0.16, 0.05, 0.96);
                float r_th = (1.0 - r_cov * 0.82) - r_overcast * 0.12;
                float r_cl = smoothstep(r_th, r_th + 0.20, r_macro) * smoothstep(0.02, 0.14, refl_dir.y);
                vec3 r_cl_col = mix(vec3(0.03, 0.04, 0.09), mix(vec3(0.95, 0.88, 0.78), vec3(1.0, 0.62, 0.36), sunset_t), day_t);
                r_cl_col = mix(r_cl_col, vec3(0.32, 0.36, 0.44) * mix(0.12, 1.0, day_t), r_overcast * 0.60)
                         + vec3(0.55, 0.72, 1.0) * scene.wind_params.w * 0.55;
                refl_col = mix(refl_col, r_cl_col, r_cl * mix(0.48, 0.78, r_overcast));
            }

            // Gece: gümüş-mavi ay yolu + yansıyan aurora tonu (gündüz suyu etkilenmez)
            float water_night = smoothstep(0.02, -0.20, sun_dir.y) * (1.0 - clamp(max(scene.weather_params.x, scene.weather_params.y * 0.85), 0.0, 1.0) * 0.9);
            if (water_night > 0.005) {
                vec3 moon_ref = -sun_dir;
                float m_rd = max(dot(refl_dir, moon_ref), 0.0);
                float moon_up = smoothstep(-0.02, 0.10, moon_ref.y);
                float moon_path = (pow(m_rd, 900.0) * 3.0 + pow(m_rd, 120.0) * 0.55 + pow(m_rd, 14.0) * 0.05) * moon_up;
                refl_col += vec3(0.62, 0.78, 1.0) * moon_path * water_night * shadow * 0.6;
                if (refl_dir.y > 0.04) {
                    refl_col += aurora_ribbon(refl_dir, time) * water_night * 0.85;
                }
            }

#if WATER_PASS == 1
            // 1) Düzlemsel Y = 64 m su yansıması (zoom ve aşağı bakışta bile ekran dışındaki tüm ağaç/dağları yansıtır!)
            float planar_plane_w = 1.0 - smoothstep(0.65, 1.85, abs(v_world_pos.y - 64.0));
            if (cam_pos.y > 64.02 && planar_plane_w > 0.01) {
                vec2 p_uv = clamp(
                    (gl_FragCoord.xy / max(scene.screen_hud_params.xy, vec2(1.0))) + wn.xz * (0.022 / (1.0 + dist * 0.012)),
                    vec2(0.002),
                    vec2(0.998)
                );
                vec4 pr = texture(planar_refl_tex, p_uv);
                refl_col = mix(refl_col, pr.rgb, clamp(pr.a, 0.0, 1.0) * planar_plane_w * 0.96);
            }
            // 2) Yüksek dağ gölleri (Y != 64 m) için ekran-uzayı su yansıması (SSR) yedeği
            if (planar_plane_w < 0.5 && cam_pos.y > v_world_pos.y - 0.1 && dist < 280.0 && refl_curve > 0.06) {
                vec3 wn_ssr = normalize(vec3(wn.x * 0.30, max(wn.y, 0.90), wn.z * 0.30));
                vec3 r_ssr = reflect(-view_dir, wn_ssr);
                if (r_ssr.y > -0.06) {
                    float ssr_jit = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
                    vec3 p_start = v_rel_pos + vec3(0.0, 0.08, 0.0);
                    float t_prev = 0.0;
                    float t_cur = 0.65 * (0.4 + 0.6 * ssr_jit);
                    bool ssr_hit = false;
                    vec2 hit_uv = vec2(0.0);
                    for (int si = 0; si < 10; ++si) {
                        vec3 p_s = p_start + r_ssr * t_cur;
                        vec4 clip_r = scene.view_proj * vec4(p_s, 1.0);
                        if (clip_r.w <= 0.05) {
                            break;
                        }
                        vec2 suv = (clip_r.xy / clip_r.w) * 0.5 + 0.5;
                        float rz = clip_r.z / clip_r.w;
                        if (suv.x <= 0.002 || suv.x >= 0.998 || suv.y <= 0.002 || suv.y >= 0.998 || rz <= 0.0 || rz >= 1.0) {
                            break;
                        }
                        float sz = texture(depth_tex, suv).r;
                        if (sz < 0.9999995 && rz > sz) {
                            vec4 ws_r = scene.inv_view_proj * vec4(suv * 2.0 - 1.0, sz, 1.0);
                            vec3 h_rel = ws_r.xyz / max(abs(ws_r.w), 1e-5) * sign(ws_r.w);
                            float step_span = max(t_cur - t_prev, 0.5);
                            float ray_d = length(p_s);
                            float hit_d = length(h_rel);
                            float thick = ray_d - hit_d;
                            if (thick >= -0.35 && thick < max(3.5, step_span * 2.4) && h_rel.y > v_rel_pos.y - 0.25) {
                                // 3 adımlı ikili arama (binary refinement) -> keskin dağ ve ağaç silueti
                                float lo = t_prev;
                                float hi = t_cur;
                                hit_uv = suv;
                                for (int bi = 0; bi < 3; ++bi) {
                                    float mid = 0.5 * (lo + hi);
                                    vec4 cm = scene.view_proj * vec4(p_start + r_ssr * mid, 1.0);
                                    vec2 muv = (cm.xy / max(cm.w, 1e-4)) * 0.5 + 0.5;
                                    float mz = cm.z / max(cm.w, 1e-4);
                                    float msz = texture(depth_tex, clamp(muv, vec2(0.002), vec2(0.998))).r;
                                    if (msz < 0.9999995 && mz > msz) {
                                        hi = mid;
                                        hit_uv = clamp(muv, vec2(0.002), vec2(0.998));
                                    } else {
                                        lo = mid;
                                    }
                                }
                                ssr_hit = true;
                                break;
                            }
                        }
                        t_prev = t_cur;
                        t_cur += 1.05 * pow(1.52, float(si));
                    }
                    if (ssr_hit) {
                        vec3 ssr_col = max(texture(scene_color_tex, hit_uv).rgb, vec3(0.0));
                        float edge_x = smoothstep(0.0, 0.08, min(hit_uv.x, 1.0 - hit_uv.x));
                        float edge_y = smoothstep(0.0, 0.14, min(hit_uv.y, 1.0 - hit_uv.y));
                        float dist_f = 1.0 - smoothstep(180.0, 280.0, dist);
                        float ssr_w = edge_x * edge_y * dist_f * 0.88;
                        refl_col = mix(refl_col, ssr_col, ssr_w);
                    }
                }
            }
#endif

            // Keskin güneş parıltıları (sparkle glint + dar + geniş güneş yolu)
            vec3 half_v = normalize(light_dir + view_dir);
            float ndoth = max(dot(wn, half_v), 0.0);
            float glint_n = noise2(wp * 9.5 - w_drift * 1.45 + vec2(time * 0.9, -time * 0.7));
            float spec_sparkle = pow(ndoth, 768.0) * (0.65 + 1.35 * smoothstep(0.48, 0.86, glint_n)) * active_int * shadow;
            float spec_tight = pow(ndoth, 220.0) * active_int * shadow;
            float spec_broad = pow(ndoth, 32.0) * active_int * shadow * 0.16;

            // Gerçek sahne derinliği (depth_tex) ve ekran-uzayı kırılma (scene_color_tex)
            float ray_depth = 24.0;
            float vert_depth = 18.0;
            vec3 underwater_bg = vec3(0.0);
#if WATER_PASS == 1
            vec2 screen_uv = clamp(gl_FragCoord.xy / max(scene.screen_hud_params.xy, vec2(1.0)), vec2(0.001), vec2(0.999));
            float raw_scene_z = texture(depth_tex, screen_uv).r;
            // D32_SFLOAT normal-Z'de z_near=0.1m iken 500m'de z=0.9998 olur; 0.9999995 ile 1km+ boyunca sıfır kesilme!
            if (raw_scene_z < 0.9999995) {
                vec4 clip_s = vec4(screen_uv * 2.0 - 1.0, raw_scene_z, 1.0);
                vec4 world_s = scene.inv_view_proj * clip_s;
                vec3 scene_rel = world_s.xyz / max(abs(world_s.w), 1e-5) * sign(world_s.w);
                float far_d_t = smoothstep(540.0, 960.0, dist);
                ray_depth = mix(clamp(length(scene_rel) - dist, 0.0, 48.0), 24.0, far_d_t);
                vert_depth = mix(clamp(v_rel_pos.y - scene_rel.y, 0.0, 36.0), 18.0, far_d_t);
            }

            // Kırılmış UV ile su altı sahne rengini oku (sığ kıyıda taşmaları azalt!)
            float refr_strength = 0.032 * smoothstep(0.15, 2.2, min(ray_depth, vert_depth * 1.4)) / (1.0 + dist * 0.035);
            vec2 refr_uv = clamp(screen_uv + wn.xz * refr_strength, vec2(0.002), vec2(0.998));
            float raw_refr_z = texture(depth_tex, refr_uv).r;
            vec2 valid_uv = (raw_refr_z > gl_FragCoord.z) ? refr_uv : screen_uv;
            underwater_bg = texture(scene_color_tex, valid_uv).rgb;
#endif

            // Kıyıya yakınlık: gerçek derinlik + organik kıyı gürültüsü (tüm LOD'larda tutarlı!)
            float coast_n = noise2(wp * 0.52) * 0.62 + noise2(wp * 1.85) * 0.38;
            float depth_shore = 1.0 - smoothstep(0.04, 1.45, vert_depth + (coast_n - 0.5) * 0.22);
            float ao_raw = clamp((0.96 - v_ao) * 2.9, 0.0, 1.0);
            float shore = max(depth_shore, is_smooth ? 0.0 : ao_raw * 0.65);
            float shallow_band = 1.0 - smoothstep(0.3, 8.5, vert_depth);
            float shoal_macro = noise2(wp * 0.008) * 0.65 + noise2(wp * 0.025) * 0.35;

            // Fiziksel Beer-Lambert soğurma: berrak soğuk dağ sığlığı -> derin Kuzey fiyort mavisi -> koyu arduvaz derinlik
            float eff_ray_depth = max(ray_depth, vert_depth * 0.85);
            vec3 beer_t = exp(-eff_ray_depth * vec3(0.42, 0.19, 0.14));
            float mid_weight = exp(-vert_depth * 0.085);
            float shallow_weight = clamp(max(shallow_band, river_t * 0.45), 0.0, 1.0);

            vec3 shallow_col = mix(vec3(0.008, 0.028, 0.042), vec3(0.038, 0.165, 0.215), day_t);
            vec3 mid_col     = mix(vec3(0.004, 0.016, 0.032), vec3(0.012, 0.082, 0.145), day_t);
            vec3 deep_col    = mix(vec3(0.002, 0.008, 0.020), vec3(0.004, 0.022, 0.058), day_t);
            vec3 water_col = mix(deep_col, mid_col, clamp(mid_weight + shoal_macro * 0.14, 0.0, 1.0));
            water_col = mix(water_col, shallow_col, clamp(shallow_band * 0.90, 0.0, 1.0));
            vec3 water_body = water_col * (0.48 + 0.52 * shadow);

            // Dalga tepelerinden arkadan süzülen serin buzul-yeşim subsurface scattering (SSS)
            float wave_crest_h = clamp((w1 + w2) * 14.0 * dist_norm_damp + 0.5, 0.0, 1.0);
            float sss_back = pow(max(dot(-view_dir, light_dir), 0.0), 3.2);
            float sss_graz = pow(1.0 - ndotv, 2.2);
            float sss_amt = (sss_back * 0.72 + sss_graz * 0.28) * wave_crest_h * shadow * active_int;
            vec3 water_sss = mix(vec3(0.012, 0.09, 0.12), vec3(0.045, 0.28, 0.34), day_t) * sss_amt * (0.38 + 0.28 * shallow_weight);
            water_body += water_sss;

            // Kırılmış su altı görüntüsü ile su gövdesinin sade, berrak Beer-Lambert birleşimi
            // (Yüzeyde yapay Voronoi benek/kostik katmanı yok: gerçekçi sakin Alp suyu)
            vec3 refr_lit = underwater_bg * beer_t + water_body * (1.0 - beer_t);

            // İki bantlı doğal kıyı köpüğü: kıyıya vuran ince dalga çizgisi + çekilen dantelli kabarcık şeridi
            float shore_edge = (1.0 - smoothstep(0.02, 0.42, vert_depth + (coast_n - 0.5) * 0.14))
                * smoothstep(0.0, 0.045, vert_depth);
            float shore_zone = (1.0 - smoothstep(0.08, 0.95, vert_depth + (coast_n - 0.5) * 0.20))
                * smoothstep(0.02, 0.12, vert_depth);
            float lap_phase = noise2(wp * 0.35) * 3.2;
            float lap_wave = sin(vert_depth * 7.2 - time * 2.1 + coast_n * 4.8 + lap_phase);
            float foam_lace = noise2(wp * 2.4 - w_drift * 0.40) * 0.55 + noise2(wp * 6.8 + w_drift * 0.28) * 0.45;
            float bubble_dots = smoothstep(0.62, 0.90, noise2(wp * 13.5 - w_drift * 0.25));
            float surf_line = shore_edge * smoothstep(0.32, 0.85, foam_lace + 0.18 * lap_wave) * 0.58;
            float receding_lace = shore_zone
                * smoothstep(0.38, 0.90, lap_wave * 0.5 + 0.5)
                * smoothstep(0.50, 0.84, foam_lace)
                * (0.55 + 0.45 * bubble_dots)
                * 0.44;
            float shore_foam = (surf_line + receding_lace) * (1.0 - smoothstep(55.0, 140.0, dist));

            float wind_gust = smoothstep(6.5, 11.5, wind_spd);
            float crest = smoothstep(
                0.78,
                0.95,
                noise2(wp * 0.85 - w_drift * 0.75) * 0.6 + noise2(wp * 2.4 - w_drift * 1.1) * 0.4
            );
            float whitecap = crest * wind_gust * (1.0 - smoothstep(100.0, 260.0, dist)) * 0.24;
            float foam_mask = clamp(shore_foam + ripple_foam * 0.35 + whitecap, 0.0, 1.0);
            vec3 foam_col = mix(vec3(0.20, 0.27, 0.36), vec3(0.92, 0.96, 0.99), day_t) * (0.64 + 0.36 * shadow);

            // Kıyının tam ucunda yumuşak Fresnel sönümü -> taş/kum ile su arasında pürüzsüz geçiş
            float edge_fade = smoothstep(0.0, 0.45, vert_depth);
            vec3 surf_lit = mix(refr_lit, refl_col, clamp(refl_curve * 0.90 * edge_fade, 0.0, 0.92));
            surf_lit += light_col * (spec_sparkle * 1.8 + spec_tight * 1.25 + spec_broad * 0.85) * edge_fade;
            surf_lit = mix(surf_lit, foam_col, foam_mask * 0.72);

            float surf_alpha = 1.0;

            float water_surf_y = v_world_pos.y;
            float sub_t_water = cam_in_water
                ? ((cam_pos.y <= 64.5)
                    ? smoothstep(64.25, 63.35, cam_pos.y)
                    : smoothstep(water_surf_y + 0.25, water_surf_y - 0.15, cam_pos.y))
                : 0.0;
            sub_t = sub_t_water;
            if (sub_t_water > 0.001) {
                // Su altından yukarı bakış: berrak Snell Penceresi + canlı güneş kırılması + doğal TIR halkası
                float up_cos = max(dot(-wn, view_dir), 0.0);
                float snell_win = smoothstep(0.36, 0.64, up_cos);
                vec3 tir_col = mix(vec3(0.005, 0.024, 0.036), vec3(0.018, 0.185, 0.205), day_t);
                vec3 sky_up = sky_gradient(-view_dir + wn * 0.16, light_dir) * mix(0.55, 0.88, day_t) * vec3(0.72, 0.96, 0.98);
                float uw_sun_disc = pow(max(dot(-view_dir + wn * 0.12, light_dir), 0.0), 48.0) * active_int * snell_win;
                sky_up += light_col * uw_sun_disc * 1.45;
                vec3 snell_lit = mix(tir_col, sky_up, snell_win);
                float snell_alpha = mix(0.74, 0.18, snell_win);
                lit = mix(surf_lit, snell_lit, sub_t_water);
                out_alpha = mix(surf_alpha, snell_alpha, sub_t_water);
            } else {
                lit = surf_lit;
                out_alpha = surf_alpha;
            }
        }
