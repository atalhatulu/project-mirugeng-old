#version 460

layout(location = 0) in vec2 v_uv;

layout(set = 0, binding = 0) uniform sampler2D src_tex;
layout(set = 0, binding = 1) uniform sampler2D aux_tex;

layout(push_constant) uniform PostPush {
    vec4 params;     // x: mode (0=down, 1=blurH, 2=blurV, 3=final), y: exposure, z: bloom_str, w: threshold
    vec4 texel_fxaa; // x: 1/w, y: 1/h, z: fxaa_on, w: vignette_str
    vec4 underwater; // x: cam_depth (< -0.5 su altı), y: water_depth_m, z: time, w: submerge_t (0..1)
    vec4 sun_screen; // xy: kırılmış güneş ekran UV, z: güneş görünürlüğü (0..1), w: day_t (0..1)
} pc;

layout(location = 0) out vec4 out_color;

// AgX filmik ton haritalama (Blender 4.x / Troy Sobotka uyumlu):
// Sıcak güneş ve bulut parlamalarını kremamsı doğal beyaza yumuşakça yuvarlar,
// doygun yeşil ve beyazları sertçe kesmeden (clipping) resimsel geçiş verir.
// Çıktı doğrudan sRGB (ekran gama) uzayındadır.
vec3 agx_default_contrast_approx(vec3 x) {
    vec3 x2 = x * x;
    vec3 x4 = x2 * x2;
    return + 15.5     * x4 * x2
           - 40.14    * x4 * x
           + 31.96    * x4
           - 6.868    * x2 * x
           + 0.4298   * x2
           + 0.1191   * x
           - 0.00232;
}

vec3 agx_tonemap_srgb(vec3 hdr) {
    const mat3 agx_mat = mat3(
        0.842479062253094, 0.0423282422610123, 0.0423756549057051,
        0.0784335999999992, 0.878468636469772, 0.0784336,
        0.0792237451477643, 0.0791661274605434, 0.879142973793104
    );
    const mat3 agx_mat_inv = mat3(
        1.19687900512017, -0.0528968517574562, -0.0529716355144438,
        -0.0980208811401368, 1.15190312990417, -0.0980434501171241,
        -0.0990297440797205, -0.0989611768448433, 1.15107367264116
    );
    const float min_ev = -12.47393;
    const float max_ev = 4.026069;

    // ACES'ten AgX'e geçişte orta ton parlaklığını dengeli tutan hafif pozlama uyumu
    vec3 val = max(hdr, vec3(0.0)) * 1.22;
    val = agx_mat * val;
    val = clamp(log2(max(val, vec3(1e-10))), min_ev, max_ev);
    val = (val - min_ev) / (max_ev - min_ev);
    val = agx_default_contrast_approx(val);
    val = agx_mat_inv * val;
    return clamp(val, 0.0, 1.0);
}

float luma_srgb(vec3 c) {
    return dot(c, vec3(0.299, 0.587, 0.114));
}

// Yumuşak resimsel renk derecelendirme (perceptual/sRGB uzayında, AgX sonrası):
// kaldırılmış doğal gölgeler + sıcak altın ışıklar + dengeli doygunluk + gece korumalı hafif S-eğrisi
vec3 apply_stylized_grade(vec3 srgb) {
    float day_t = pc.sun_screen.w;
    float luma = dot(srgb, vec3(0.2126, 0.7152, 0.0722));
    // Aşırı doygun ham RGB uçlarını yumuşatan doğal Lay of the Land canlılığı
    float max_c = max(srgb.r, max(srgb.g, srgb.b));
    float min_c = min(srgb.r, min(srgb.g, srgb.b));
    float sat = max_c - min_c;
    float sat_scale = mix(1.04, 0.88, smoothstep(0.32, 0.76, sat));
    vec3 c = max(mix(vec3(luma), srgb, sat_scale), vec3(0.0));

    // Soğuk Kuzey / Alp renk dengesi: serin berrak gölgeler + temiz nötr-serin ışıklar
    float sh_w = (1.0 - smoothstep(0.05, 0.44, luma)) * day_t;
    float hi_w = smoothstep(0.54, 0.94, luma) * day_t;
    c *= mix(vec3(1.0), vec3(0.95, 0.985, 1.05), sh_w * 0.36);
    c *= mix(vec3(1.0), vec3(0.98, 1.00, 1.03), hi_w * 0.24);

    // Çok hafif filmik S-eğrisi (kaldırılmış gölgeleri ezmeden derinlik korur)
    vec3 cc = clamp(c, 0.0, 1.0);
    vec3 s_curve = cc * cc * (3.0 - 2.0 * cc);
    float s_amt = mix(0.018, 0.065, day_t);
    return clamp(mix(cc, s_curve, s_amt), 0.0, 1.0);
}

float ign_dither(vec2 frag_coord) {
    return fract(52.9829189 * fract(dot(frag_coord, vec2(0.06711056, 0.00583715))));
}

// Ağaç dalları ve dağ sırtları arasından süzülen 16-adımlı ekran-uzayı güneş huzmeleri (TerraForged God Rays)
vec3 above_water_god_rays(vec2 uv) {
    if (pc.sun_screen.z <= 0.02 || pc.sun_screen.w <= 0.04 || pc.underwater.x < -0.5) {
        return vec3(0.0);
    }
    vec2 sun_uv = pc.sun_screen.xy;
    float aspect = pc.texel_fxaa.y / max(pc.texel_fxaa.x, 1e-6);
    float sd = length((uv - sun_uv) * vec2(aspect, 1.0));
    if (sd > 1.45) {
        return vec3(0.0);
    }
    vec2 delta = (sun_uv - uv) * (0.86 / 16.0);
    float jitter = ign_dither(gl_FragCoord.xy);
    vec2 cur = uv + delta * jitter;
    float decay = 1.0;
    vec3 shafts = vec3(0.0);
    for (int i = 0; i < 16; ++i) {
        vec2 sc = clamp(cur, vec2(0.002), vec2(0.998));
        vec3 s = max(texture(aux_tex, sc).rgb, vec3(0.0));
        shafts += s * decay;
        decay *= 0.91;
        cur += delta;
    }
    // Güneş dağın/ağacın arkasındaysa iç hale otomatik söner, yalnızca açıklıklardan huzme süzülür!
    vec3 sun_center = max(texture(aux_tex, clamp(sun_uv, vec2(0.002), vec2(0.998))).rgb, vec3(0.0));
    float sun_open = clamp(max(sun_center.r, sun_center.g) * 0.85, 0.0, 1.0);
    float radial = exp(-sd * 1.55) * smoothstep(1.45, 0.04, sd);
    float tight_corona = exp(-sd * 10.5) * 0.08 * sun_open;
    vec3 warm_sun = vec3(1.06, 0.86, 0.56);
    return (shafts * (0.125 * radial) + warm_sun * tight_corona) * pc.sun_screen.z * pc.sun_screen.w;
}

vec3 sample_ldr(vec2 uv, vec3 bloom_and_rays, float exposure) {
    vec3 hdr = max(texture(src_tex, uv).rgb, vec3(0.0)) * exposure + bloom_and_rays;
    vec3 srgb = agx_tonemap_srgb(hdr);
    return apply_stylized_grade(srgb);
}

float uw_hash21(vec2 p) {
    p = fract(p * vec2(127.1, 311.7));
    p += dot(p, p + 34.53);
    return fract(p.x * p.y);
}

vec2 uw_refract_uv(vec2 uv, float depth_m, float t, float sub_t) {
    float surf_str = mix(0.36, 1.0, exp(-depth_m * 0.085));
    float edge = smoothstep(0.0, 0.07, min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y)));
    vec2 w1 = vec2(
        sin(uv.y * 17.0 + t * 2.1 + cos(uv.x * 11.0 - t * 1.4)),
        cos(uv.x * 15.0 - t * 1.8 + sin(uv.y * 13.0 + t * 1.6))
    );
    vec2 w2 = vec2(
        cos(uv.y * 31.0 - t * 2.9 + uv.x * 9.0),
        sin(uv.x * 27.0 + t * 2.4 - uv.y * 8.0)
    );
    vec2 off = (w1 * 0.68 + w2 * 0.32) * 0.0026 * surf_str * edge * sub_t;
    return clamp(uv + off, vec2(0.001), vec2(0.999));
}

vec3 uw_god_rays(vec2 uv, float aspect, float depth_m, float t, float sub_t) {
    float sun_vis = pc.sun_screen.z;
    float day_t = pc.sun_screen.w;
    if (sun_vis <= 0.005 || day_t <= 0.02) {
        return vec3(0.0);
    }
    vec2 sun_uv = pc.sun_screen.xy;
    vec2 to_sun = uv - sun_uv;
    vec2 to_sun_a = vec2(to_sun.x * aspect, to_sun.y);
    float dist = length(to_sun_a);
    float ang = atan(to_sun_a.y, to_sun_a.x);

    // Yüzey dalgalarıyla titreşen çoklu hacimsel güneş huzmeleri (crepuscular shafts)
    float s1 = sin(ang * 9.0 + t * 0.55) * 0.5 + 0.5;
    float s2 = sin(ang * 17.0 - t * 0.82 + 1.7) * 0.5 + 0.5;
    float s3 = cos(ang * 25.0 + t * 1.15 - dist * 3.5) * 0.5 + 0.5;
    float shafts = pow(s1 * 0.50 + s2 * 0.32 + s3 * 0.18, 2.2);

    // Bloom tamponundan güneşe doğru 3 adımlı radyal parlaklık örneklemesi (Snell penceresi uyumu)
    float sky_occ = 0.0;
    vec2 step_uv = (sun_uv - uv) * 0.18;
    vec2 su = uv;
    for (int i = 0; i < 3; ++i) {
        su = clamp(su + step_uv, vec2(0.01), vec2(0.99));
        vec3 b = max(texture(aux_tex, su).rgb, vec3(0.0));
        sky_occ += max(b.r, max(b.g, b.b));
    }
    sky_occ = clamp(sky_occ * 0.38 + 0.32, 0.25, 1.35);

    float radial_fade = exp(-dist * 1.45) * smoothstep(1.65, 0.05, dist);
    float depth_fade = exp(-depth_m * 0.042);
    float strength = shafts * radial_fade * sky_occ * sun_vis * day_t * depth_fade * sub_t * 0.42;
    vec3 ray_col = mix(vec3(0.28, 0.82, 0.90), vec3(0.72, 0.98, 0.96), clamp(exp(-depth_m * 0.09), 0.0, 1.0));
    return ray_col * strength;
}

vec3 uw_motes(vec2 uv, float aspect, float t, float day_t, float depth_m, float sub_t) {
    vec3 acc = vec3(0.0);
    float light_level = mix(0.14, 1.0, day_t) * exp(-depth_m * 0.025);
    vec3 mote_col = mix(vec3(0.24, 0.62, 0.76), vec3(0.74, 0.98, 1.00), exp(-depth_m * 0.08));

    for (int layer = 0; layer < 2; ++layer) {
        float scale = (layer == 0) ? 14.0 : 24.0;
        float speed = (layer == 0) ? 0.036 : 0.022;
        vec2 p = vec2(uv.x * aspect, uv.y) * scale;
        p.y += t * speed * scale; // Yükselen mikro kabarcıklar / planktonlar
        vec2 cell = floor(p);
        vec2 f = fract(p) - 0.5;

        float r1 = uw_hash21(cell + float(layer) * 41.3);
        if (r1 > 0.84) {
            float r2 = uw_hash21(cell + vec2(17.7, 63.1) + float(layer) * 19.1);
            float r3 = uw_hash21(cell + vec2(91.3, 12.9) + float(layer) * 7.7);
            vec2 center = vec2(
                (r2 - 0.5) * 0.58 + sin(t * (0.9 + r3 * 1.1) + r1 * 62.8) * 0.12,
                (r3 - 0.5) * 0.58
            );
            float d = length(f - center);
            float rad = mix(0.035, 0.085, (r1 - 0.84) / 0.16);
            float glow = smoothstep(rad, rad * 0.15, d);
            float pulse = 0.65 + 0.35 * sin(t * (1.8 + r2 * 2.4) + r3 * 40.0);
            float layer_w = (layer == 0) ? 0.24 : 0.14;
            acc += mote_col * glow * pulse * layer_w;
        }
    }
    return acc * light_level * sub_t;
}

vec3 sample_ldr_uw(vec2 uv, vec3 bloom_val, float exposure, vec3 uw_tint, vec3 uw_add, float sub_t) {
    vec3 raw_hdr = max(texture(src_tex, uv).rgb, vec3(0.0));
    if (sub_t > 0.001) {
        vec2 dv = uv - vec2(0.5);
        vec2 ca_off = dv * (0.0022 * sub_t);
        float r_ch = max(texture(src_tex, clamp(uv + ca_off, vec2(0.001), vec2(0.999))).r, 0.0);
        float b_ch = max(texture(src_tex, clamp(uv - ca_off, vec2(0.001), vec2(0.999))).b, 0.0);
        raw_hdr = vec3(mix(raw_hdr.r, r_ch, 0.55), raw_hdr.g, mix(raw_hdr.b, b_ch, 0.55));
    }
    vec3 hdr = (raw_hdr * exposure + bloom_val) * uw_tint + uw_add;
    vec3 srgb = agx_tonemap_srgb(hdr);
    return apply_stylized_grade(srgb);
}

void main() {
    int mode = int(pc.params.x + 0.5);
    vec2 ts = pc.texel_fxaa.xy;

    if (mode == 8) {
        // Yarım çözünürlüklü 28-adımlı derinlik + bulut maskeli Alp güneş huzmeleri (God Rays -> gtao_raw)
        float sun_vis = pc.sun_screen.z;
        float day_t = pc.sun_screen.w;
        if (sun_vis <= 0.015 || day_t <= 0.03) {
            out_color = vec4(0.0, 0.0, 0.0, 1.0);
            return;
        }
        vec2 sun_uv = pc.sun_screen.xy;
        float aspect = pc.texel_fxaa.y / max(pc.texel_fxaa.x, 1e-6);
        float sd = length((v_uv - sun_uv) * vec2(aspect, 1.0));
        if (sd > 1.38) {
            out_color = vec4(0.0, 0.0, 0.0, 1.0);
            return;
        }
        bool has_clouds = (pc.params.w > 0.5);
        vec2 delta = (sun_uv - v_uv) * (0.88 / 14.0);
        float jitter = ign_dither(gl_FragCoord.xy);
        vec2 cur = v_uv + delta * jitter;
        float decay = 1.0;
        float accum = 0.0;
        for (int i = 0; i < 14; ++i) {
            if (cur.x <= 0.001 || cur.x >= 0.999 || cur.y <= 0.001 || cur.y >= 0.999) {
                break;
            }
            float d = texture(aux_tex, cur).r;
            float open_sky = step(0.9999995, d);
            if (open_sky > 0.5 && has_clouds) {
                float cloud_a = clamp(texture(src_tex, cur).a, 0.0, 1.0);
                open_sky *= (1.0 - cloud_a * 0.78);
            }
            accum += open_sky * decay;
            decay *= 0.88;
            cur += delta;
        }
        float d0 = texture(aux_tex, v_uv).r;
        float fg_boost = (d0 >= 0.9999995) ? 0.52 : 1.0;
        float radial = exp(-sd * 1.48) * smoothstep(1.38, 0.02, sd);
        float shaft = clamp((accum / 6.5) * radial * fg_boost, 0.0, 1.5);
        out_color = vec4(shaft, 0.0, 0.0, 1.0);
        return;
    }

    if (mode == 10) {
        // Tam çözünürlüklü 4-örnekli yumuşatılmış + toplamalı soğuk Alp güneş huzmeleri (ek blur geçişi olmadan!)
        vec2 off = ts * 1.15;
        float shaft = 0.25 * (
            texture(src_tex, clamp(v_uv + vec2(-off.x, -off.y), vec2(0.001), vec2(0.999))).r
          + texture(src_tex, clamp(v_uv + vec2( off.x, -off.y), vec2(0.001), vec2(0.999))).r
          + texture(src_tex, clamp(v_uv + vec2(-off.x,  off.y), vec2(0.001), vec2(0.999))).r
          + texture(src_tex, clamp(v_uv + vec2( off.x,  off.y), vec2(0.001), vec2(0.999))).r
        );
        if (shaft < 0.0015) {
            discard;
        }
        float sunset_t = clamp(pc.params.y, 0.0, 1.0);
        float sun_vis = pc.sun_screen.z;
        float day_t = pc.sun_screen.w;
        vec3 shaft_col = mix(vec3(0.84, 0.93, 1.05), vec3(1.12, 0.78, 0.56), sunset_t);
        float strength = (0.30 + 0.28 * sunset_t) * sun_vis * day_t;
        out_color = vec4(shaft_col * (shaft * strength), 0.0);
        return;
    }

    if (mode == 5 || mode == 6) {
        // GTAO tek-geçişli 5-örnekli 2B çapraz kenar-korumalı (bilateral) filtre (2 geçiş yerine 1 geçiş!)
        vec2 c0 = texture(src_tex, v_uv).rg;
        float ao0 = c0.r;
        float d0 = c0.g;
        if (d0 >= 50000.0) {
            out_color = vec4(1.0, d0, 0.0, 1.0);
            return;
        }
        float sum = ao0 * 0.36;
        float w_sum = 0.36;
        float depth_tol = 0.05 * d0 + 0.09;
        vec2 offs[4] = vec2[4](
            vec2(-ts.x * 1.25, 0.0), vec2(ts.x * 1.25, 0.0),
            vec2(0.0, -ts.y * 1.25), vec2(0.0, ts.y * 1.25)
        );
        for (int i = 0; i < 4; ++i) {
            vec2 cn = texture(src_tex, clamp(v_uv + offs[i], vec2(0.001), vec2(0.999))).rg;
            float wn = (cn.g < 50000.0) ? 0.16 * exp(-abs(cn.g - d0) / depth_tol) : 0.0;
            sum += cn.r * wn;
            w_sum += wn;
        }
        out_color = vec4(sum / max(w_sum, 1e-4), d0, 0.0, 1.0);
        return;
    }

    if (mode == 7) {
        // Tam çözünürlüklü derinlik-duyarlı GTAO harmanlama (gökyüzü atlanır, HDR color_target *= ao)
        float d_raw = texture(aux_tex, v_uv).r;
        if (d_raw >= 0.9999995) {
            discard;
        }
        vec2 c0 = texture(src_tex, v_uv).rg;
        vec2 off = ts * 0.5;
        vec2 s0 = texture(src_tex, clamp(v_uv + vec2(-off.x, -off.y), vec2(0.001), vec2(0.999))).rg;
        vec2 s1 = texture(src_tex, clamp(v_uv + vec2( off.x, -off.y), vec2(0.001), vec2(0.999))).rg;
        vec2 s2 = texture(src_tex, clamp(v_uv + vec2(-off.x,  off.y), vec2(0.001), vec2(0.999))).rg;
        vec2 s3 = texture(src_tex, clamp(v_uv + vec2( off.x,  off.y), vec2(0.001), vec2(0.999))).rg;
        float ref_d = c0.g;
        if (ref_d >= 50000.0) {
            ref_d = min(min(s0.g, s1.g), min(s2.g, s3.g));
        }
        if (ref_d >= 50000.0) {
            discard;
        }
        float tol = 0.06 * ref_d + 0.12;
        float w0 = (s0.g < 50000.0) ? exp(-abs(s0.g - ref_d) / tol) : 0.0;
        float w1 = (s1.g < 50000.0) ? exp(-abs(s1.g - ref_d) / tol) : 0.0;
        float w2 = (s2.g < 50000.0) ? exp(-abs(s2.g - ref_d) / tol) : 0.0;
        float w3 = (s3.g < 50000.0) ? exp(-abs(s3.g - ref_d) / tol) : 0.0;
        float wc = (c0.g < 50000.0) ? 1.25 : 0.0;
        float w_sum = wc + w0 + w1 + w2 + w3;
        float ao = (w_sum > 1e-4) ? ((c0.r * wc + s0.r * w0 + s1.r * w1 + s2.r * w2 + s3.r * w3) / w_sum) : 1.0;
        float dark = clamp(1.0 - ao, 0.0, 0.70);
        if (dark < 0.002) {
            discard;
        }
        // Standart alpha harmanlama ile saf çarpımsal temas gölgesi: dst = dst * (1 - dark)
        out_color = vec4(0.0, 0.0, 0.0, dark);
        return;
    }

    if (mode == 4) {
        // Derinlik-duyarlı (bilateral) 5-örnekli yarım-çözünürlüklü bulut harmanlama:
        // Ağaç, kuş ve arazi kenarlarına bulutun veya gökyüzüne boşluğun sızmasını (mavimsi halo) engeller.
        float d0 = texture(aux_tex, v_uv).r;
        bool sky0 = (d0 >= 0.9999995);
        // Kamera bulut tabanının altında ve su üstündeyken yakın ağaç/kuş/arazi üzerine yarım-çözünürlük bulut sızmasın
        if (!sky0 && pc.params.y > 0.5 && d0 < 0.99995) {
            discard;
        }
        // Derinlik-duyarlı (bilateral) 3x3 Gauss yarım-çözünürlüklü bulut harmanlama:
        // Gökyüzünde IGN titreşimini tamamen ipeksi eritir (0 kumlanma, 0 dilim),
        // ağaç/dağ kenarlarında ise tam-çözünürlük derinlik maskesiyle sıfır hare bırakır.
        vec2 off = ts * 1.15;
        vec2 uvs[9] = vec2[9](
            v_uv,
            v_uv + vec2(-off.x,  0.0),
            v_uv + vec2( off.x,  0.0),
            v_uv + vec2( 0.0,   -off.y),
            v_uv + vec2( 0.0,    off.y),
            v_uv + vec2(-off.x, -off.y),
            v_uv + vec2( off.x, -off.y),
            v_uv + vec2(-off.x,  off.y),
            v_uv + vec2( off.x,  off.y)
        );
        float base_w[9] = float[9](
            0.22,
            0.12, 0.12, 0.12, 0.12,
            0.075, 0.075, 0.075, 0.075
        );
        vec4 sum = vec4(0.0);
        float w_sum = 0.0;
        for (int i = 0; i < 9; ++i) {
            vec2 u = clamp(uvs[i], vec2(0.0), vec2(1.0));
            float di = texture(aux_tex, u).r;
            bool skyi = (di >= 0.9999995);
            // Gökyüzü ile ön-plan (ağaç/kuş/arazi) pikselleri asla birbirine karışmasın
            float wd = (sky0 == skyi) ? (sky0 ? 1.0 : exp(-abs(d0 - di) * 4000.0)) : 0.0;
            // Gökyüzü pikselinde yarım-çözünürlüklü örnek kuş/ağaç tarafından sıfırlandıysa ağırlığını bastır
            vec4 ci = texture(src_tex, u);
            float w = base_w[i] * wd;
            if (sky0 && ci.a < 0.002) {
                w *= 0.02;
            }
            sum += ci * w;
            w_sum += w;
        }
        vec4 c = (w_sum > 1e-4) ? (sum / w_sum) : vec4(0.0);
        if (c.a < 0.002) {
            discard;
        }
        out_color = vec4(max(c.rgb, vec3(0.0)), clamp(c.a, 0.0, 0.99));
        return;
    }

    if (mode == 0) {
        // 1/4 çözünürlüklü yumuşak düşük-eşikli Bloom ön-filtreleme (4 bilinear örnek + geniş yumuşak diz):
        // Çimen uçları, su parıltısı, ufuk ve bulutlarda kör edici neon lekeler olmadan rüya gibi ılık güneş halesi
        float exposure = pc.params.y;
        float thresh = max(pc.params.w * 0.56, 0.42);
        const float knee = 0.55;

        vec3 c0 = min(max(texture(src_tex, v_uv + vec2(-1.0, -1.0) * ts).rgb, vec3(0.0)), vec3(10.0));
        vec3 c1 = min(max(texture(src_tex, v_uv + vec2( 1.0, -1.0) * ts).rgb, vec3(0.0)), vec3(10.0));
        vec3 c2 = min(max(texture(src_tex, v_uv + vec2(-1.0,  1.0) * ts).rgb, vec3(0.0)), vec3(10.0));
        vec3 c3 = min(max(texture(src_tex, v_uv + vec2( 1.0,  1.0) * ts).rgb, vec3(0.0)), vec3(10.0));

        // Karis benzeri parlak nokta söndürme ağırlıkları (1 px ateşböceği/yıldız titremesini önler)
        float w0 = 1.0 / (1.0 + max(c0.r, max(c0.g, c0.b)));
        float w1 = 1.0 / (1.0 + max(c1.r, max(c1.g, c1.b)));
        float w2 = 1.0 / (1.0 + max(c2.r, max(c2.g, c2.b)));
        float w3 = 1.0 / (1.0 + max(c3.r, max(c3.g, c3.b)));
        vec3 avg = (c0 * w0 + c1 * w1 + c2 * w2 + c3 * w3) / max(w0 + w1 + w2 + w3, 1e-4);
        avg *= exposure;

        float br = max(avg.r, max(avg.g, avg.b));
        float rq = clamp(br - (thresh - knee), 0.0, 2.0 * knee);
        rq = (rq * rq) / (4.0 * knee + 1e-5);
        float weight = max(rq, br - thresh) / max(br, 1e-5);
        vec3 extracted = avg * clamp(weight, 0.0, 1.0);
        // Aşırı parlak uçları yumuşakça sıkıştır (neon parlaması yerine ipeksi geniş hale)
        extracted = extracted / (1.0 + extracted * 0.16);
        out_color = vec4(extracted, 1.0);
        return;
    }

    if (mode == 1 || mode == 2) {
        // Geniş ve ipeksi ayrılabilir 13-örnekli (7 bilinear) Gauss bulanıklaştırma
        vec2 dir = (mode == 1) ? vec2(ts.x, 0.0) : vec2(0.0, ts.y);
        vec3 sum = texture(src_tex, v_uv).rgb * 0.180;
        sum += texture(src_tex, v_uv + dir * 1.42).rgb * 0.215;
        sum += texture(src_tex, v_uv - dir * 1.42).rgb * 0.215;
        sum += texture(src_tex, v_uv + dir * 3.36).rgb * 0.130;
        sum += texture(src_tex, v_uv - dir * 3.36).rgb * 0.130;
        sum += texture(src_tex, v_uv + dir * 5.45).rgb * 0.065;
        sum += texture(src_tex, v_uv - dir * 5.45).rgb * 0.065;
        out_color = vec4(sum, 1.0);
        return;
    }

    // Mod 3: Lineer HDR + Yumuşak Sıcak Bloom -> AgX Filmic (sRGB) -> FXAA (+ Su Altı Efektleri)
    float exposure = pc.params.y;
    float bloom_str = pc.params.z;
    float uw_sub = pc.underwater.w;
    float uw_depth = pc.underwater.y;
    float uw_time = pc.underwater.z;

    vec2 base_uv = (uw_sub > 0.001) ? uw_refract_uv(v_uv, uw_depth, uw_time, uw_sub) : v_uv;
    vec3 bloom_cool_tint = mix(vec3(1.0), vec3(0.96, 1.00, 1.05), pc.sun_screen.w * (1.0 - uw_sub) * 0.45);
    vec3 bloom_val = (bloom_str > 0.0001)
        ? max(texture(aux_tex, base_uv).rgb, vec3(0.0)) * bloom_cool_tint * (bloom_str * 0.85)
        : vec3(0.0);
    // Su üstü güneş huzmeleri artık derinlik + bulut maskeli HDR geçişinde (mode 8-10) hesaplanır
    vec3 bloom_and_rays = bloom_val;

    vec3 uw_tint = vec3(1.0);
    vec3 uw_add = vec3(0.0);
    vec3 uw_vig_col = vec3(0.0);
    float uw_vig_mix = 0.0;

    if (uw_sub > 0.001) {
        float aspect = ts.y / max(ts.x, 1e-6);
        float day_t = pc.sun_screen.w;
        // Beer-Lambert derinlik soğurması: yüzeyde berrak soğuk Alp mavisi -> derinde koyu fiyort derinliği
        vec3 shallow_tint = vec3(0.80, 0.94, 1.00);
        vec3 deep_absorb = exp(-max(uw_depth, 0.5) * vec3(0.045, 0.014, 0.010));
        vec3 deep_tint = max(deep_absorb, vec3(0.10, 0.34, 0.52));
        vec3 target_tint = mix(shallow_tint, deep_tint, smoothstep(0.0, 24.0, uw_depth));
        uw_tint = mix(vec3(1.0), target_tint, uw_sub * 0.54);

        uw_add = uw_god_rays(base_uv, aspect, uw_depth, uw_time, uw_sub) * 0.85
               + uw_motes(v_uv, aspect, uw_time, day_t, uw_depth, uw_sub);

        vec2 dv_uw = v_uv - vec2(0.5);
        float d2_uw = dot(dv_uw, dv_uw);
        float depth_frac = clamp(uw_depth / 30.0, 0.0, 1.0);
        uw_vig_mix = clamp(d2_uw * (0.34 + 0.34 * depth_frac) * uw_sub, 0.0, 0.28);
        uw_vig_col = mix(vec3(0.006, 0.028, 0.052), vec3(0.014, 0.088, 0.145), day_t * (1.0 - depth_frac * 0.55));
    }

    vec2 dv = v_uv - vec2(0.5);
    float vig = 1.0 - dot(dv, dv) * pc.texel_fxaa.w;

    // Tutulan (alpha=10.0) veya bakılan (alpha=30.0) fiziksel bloğun yalnızca DIŞ SİLÜET konturu (iç karıncalanma 0!)
    // LINEAR örnekleyici yerine doğrudan tam piksel `texelFetch` kullanılır:
    // böylece hem FSR/su-altı altında iç yüzey sızıntısı olmaz hem de 30.0 değeri ara değerle 10.0 sanılmaz.
    ivec2 sil_sz = textureSize(src_tex, 0);
    ivec2 sil_max_p = sil_sz - ivec2(1);
    ivec2 sil_p = clamp(ivec2(floor(base_uv * vec2(sil_sz))), ivec2(0), sil_max_p);
    float a_center = texelFetch(src_tex, sil_p, 0).a;
    float sil_alpha = 0.0;
    vec3 sil_col = vec3(0.86, 0.98, 1.0);
    if (a_center < 5.0) {
        const ivec2 SIL_OFFS[12] = ivec2[12](
            ivec2( 1,  0), ivec2(-1,  0), ivec2( 0,  1), ivec2( 0, -1),
            ivec2( 1,  1), ivec2(-1,  1), ivec2( 1, -1), ivec2(-1, -1),
            ivec2( 2,  0), ivec2(-2,  0), ivec2( 0,  2), ivec2( 0, -2)
        );
        const float SIL_W[12] = float[12](
            1.00, 1.00, 1.00, 1.00,
            0.78, 0.78, 0.78, 0.78,
            0.40, 0.40, 0.40, 0.40
        );
        float w_held = 0.0;
        float w_hov = 0.0;
        for (int i = 0; i < 12; ++i) {
            float an = texelFetch(src_tex, clamp(sil_p + SIL_OFFS[i], ivec2(0), sil_max_p), 0).a;
            if (an > 5.0) {
                if (an < 20.0) {
                    w_held = max(w_held, SIL_W[i]);
                } else {
                    w_hov = max(w_hov, SIL_W[i]);
                }
            }
        }
        if (w_held > 0.001) {
            // Tutulan blok: belirgin, ince, yumuşak yanıp sönen dış silüet
            float pulse = 0.55 + 0.45 * (0.5 + 0.5 * sin(pc.underwater.z * 2.6));
            sil_col = vec3(0.86, 0.98, 1.0);
            sil_alpha = 0.85 * w_held * pulse;
        } else if (w_hov > 0.001) {
            // İmleçle bakılan blok: sabit debug çizgisi yerine yumuşak yanıp sönen sıcak kehribar silüet
            float hov_pulse = 0.25 + 0.75 * pow(max(0.0, cos(pc.underwater.z * 3.6)), 6.0);
            sil_col = vec3(1.0, 0.86, 0.52);
            sil_alpha = 0.80 * w_hov * hov_pulse;
        }
    }

    // Yumuşak voksel modu (KeyJ): hafif yumuşak odak + FXAA/RCAS keskinleştirmesini atla.
    // Voxel köşeleri ve silüet kenarları referans görseldeki gibi yumuşakça erir.
    if (pc.params.w > 0.5) {
        vec2 sr = ts * 1.25;
        vec3 acc = (uw_sub > 0.001)
            ? sample_ldr_uw(base_uv, bloom_val, exposure, uw_tint, uw_add, uw_sub) * 0.28
            : sample_ldr(base_uv, bloom_and_rays, exposure) * 0.28;
        for (int i = 0; i < 8; ++i) {
            float ang = float(i) * 0.78539816 + 0.39269908;
            float rad = (i & 1) == 0 ? 1.0 : 1.45;
            vec2 off = vec2(cos(ang), sin(ang)) * sr * rad;
            vec2 uvs = clamp(base_uv + off, vec2(0.001), vec2(0.999));
            acc += ((uw_sub > 0.001)
                ? sample_ldr_uw(uvs, bloom_val, exposure, uw_tint, uw_add, uw_sub)
                : sample_ldr(uvs, bloom_and_rays, exposure)) * 0.09;
        }
        vec3 c_soft = acc * vig;
        if (uw_vig_mix > 0.001) c_soft = mix(c_soft, uw_vig_col, uw_vig_mix);
        if (sil_alpha > 0.001) c_soft = mix(c_soft, sil_col, sil_alpha);
        out_color = vec4(c_soft, 1.0);
        return;
    }

    if (pc.texel_fxaa.z < 0.5) {
        vec3 rgb0 = (uw_sub > 0.001)
            ? sample_ldr_uw(base_uv, bloom_val, exposure, uw_tint, uw_add, uw_sub)
            : sample_ldr(base_uv, bloom_and_rays, exposure);
        vec3 c_out = rgb0 * vig;
        if (uw_vig_mix > 0.001) c_out = mix(c_out, uw_vig_col, uw_vig_mix);
        if (sil_alpha > 0.001) c_out = mix(c_out, sil_col, sil_alpha);
        out_color = vec4(c_out, 1.0);
        return;
    }


    // FSR RCAS (Robust Contrast-Adaptive Sharpening) + FXAA
    if (pc.texel_fxaa.z > 1.5) {
        vec3 n_c = (uw_sub > 0.001) ? sample_ldr_uw(base_uv + vec2(0.0, -ts.y), bloom_val, exposure, uw_tint, uw_add, uw_sub) : sample_ldr(base_uv + vec2(0.0, -ts.y), bloom_and_rays, exposure);
        vec3 s_c = (uw_sub > 0.001) ? sample_ldr_uw(base_uv + vec2(0.0,  ts.y), bloom_val, exposure, uw_tint, uw_add, uw_sub) : sample_ldr(base_uv + vec2(0.0,  ts.y), bloom_and_rays, exposure);
        vec3 w_c = (uw_sub > 0.001) ? sample_ldr_uw(base_uv + vec2(-ts.x, 0.0), bloom_val, exposure, uw_tint, uw_add, uw_sub) : sample_ldr(base_uv + vec2(-ts.x, 0.0), bloom_and_rays, exposure);
        vec3 e_c = (uw_sub > 0.001) ? sample_ldr_uw(base_uv + vec2( ts.x, 0.0), bloom_val, exposure, uw_tint, uw_add, uw_sub) : sample_ldr(base_uv + vec2( ts.x, 0.0), bloom_and_rays, exposure);
        vec3 m_c = (uw_sub > 0.001) ? sample_ldr_uw(base_uv, bloom_val, exposure, uw_tint, uw_add, uw_sub) : sample_ldr(base_uv, bloom_and_rays, exposure);
        vec3 mn = min(m_c, min(min(n_c, s_c), min(w_c, e_c)));
        vec3 mx = max(m_c, max(max(n_c, s_c), max(w_c, e_c)));
        vec3 amp = clamp(min(mn, 1.0 - mx) / max(mx, vec3(1e-4)), 0.0, 1.0);
        float w_rcas = -0.18 * dot(amp, vec3(0.3333));
        vec3 rcas = clamp((m_c + (n_c + s_c + w_c + e_c) * w_rcas) / (1.0 + 4.0 * w_rcas), 0.0, 1.0);
        vec3 c_rcas = rcas * vig;
        if (uw_vig_mix > 0.001) c_rcas = mix(c_rcas, uw_vig_col, uw_vig_mix);
        if (sil_alpha > 0.001) c_rcas = mix(c_rcas, sil_col, sil_alpha);
        out_color = vec4(c_rcas, 1.0);
        return;
    }

    vec3 rgbM = (uw_sub > 0.001)
        ? sample_ldr_uw(base_uv, bloom_val, exposure, uw_tint, uw_add, 0.0)
        : sample_ldr(base_uv, bloom_and_rays, exposure);

    vec3 rgbN = (uw_sub > 0.001)
        ? sample_ldr_uw(base_uv + vec2(0.0, -ts.y), bloom_val, exposure, uw_tint, uw_add, 0.0)
        : sample_ldr(base_uv + vec2(0.0, -ts.y), bloom_and_rays, exposure);
    vec3 rgbS = (uw_sub > 0.001)
        ? sample_ldr_uw(base_uv + vec2(0.0,  ts.y), bloom_val, exposure, uw_tint, uw_add, 0.0)
        : sample_ldr(base_uv + vec2(0.0,  ts.y), bloom_and_rays, exposure);
    vec3 rgbW = (uw_sub > 0.001)
        ? sample_ldr_uw(base_uv + vec2(-ts.x, 0.0), bloom_val, exposure, uw_tint, uw_add, 0.0)
        : sample_ldr(base_uv + vec2(-ts.x, 0.0), bloom_and_rays, exposure);
    vec3 rgbE = (uw_sub > 0.001)
        ? sample_ldr_uw(base_uv + vec2( ts.x, 0.0), bloom_val, exposure, uw_tint, uw_add, 0.0)
        : sample_ldr(base_uv + vec2( ts.x, 0.0), bloom_and_rays, exposure);

    float lumaM = luma_srgb(rgbM);
    float lumaN = luma_srgb(rgbN);
    float lumaS = luma_srgb(rgbS);
    float lumaW = luma_srgb(rgbW);
    float lumaE = luma_srgb(rgbE);

    float lumaMin = min(lumaM, min(min(lumaN, lumaS), min(lumaW, lumaE)));
    float lumaMax = max(lumaM, max(max(lumaN, lumaS), max(lumaW, lumaE)));
    float lumaRange = lumaMax - lumaMin;

    // Düz gökyüzü/arazi alanlarında erken çıkış (0 ekstra doku okuması)
    if (lumaRange < max(0.052, lumaMax * 0.125)) {
        vec3 c_base = (uw_sub > 0.001)
            ? sample_ldr_uw(base_uv, bloom_val, exposure, uw_tint, uw_add, uw_sub)
            : rgbM;
        vec3 c_out = c_base * vig;
        if (uw_vig_mix > 0.001) c_out = mix(c_out, uw_vig_col, uw_vig_mix);
        if (sil_alpha > 0.001) c_out = mix(c_out, sil_col, sil_alpha);
        out_color = vec4(c_out, 1.0);
        return;
    }

    float lumaNW = luma_srgb((uw_sub > 0.001)
        ? sample_ldr_uw(base_uv + vec2(-ts.x, -ts.y), bloom_val, exposure, uw_tint, uw_add, 0.0)
        : sample_ldr(base_uv + vec2(-ts.x, -ts.y), bloom_and_rays, exposure));
    float lumaNE = luma_srgb((uw_sub > 0.001)
        ? sample_ldr_uw(base_uv + vec2( ts.x, -ts.y), bloom_val, exposure, uw_tint, uw_add, 0.0)
        : sample_ldr(base_uv + vec2( ts.x, -ts.y), bloom_and_rays, exposure));
    float lumaSW = luma_srgb((uw_sub > 0.001)
        ? sample_ldr_uw(base_uv + vec2(-ts.x,  ts.y), bloom_val, exposure, uw_tint, uw_add, 0.0)
        : sample_ldr(base_uv + vec2(-ts.x,  ts.y), bloom_and_rays, exposure));
    float lumaSE = luma_srgb((uw_sub > 0.001)
        ? sample_ldr_uw(base_uv + vec2( ts.x,  ts.y), bloom_val, exposure, uw_tint, uw_add, 0.0)
        : sample_ldr(base_uv + vec2( ts.x,  ts.y), bloom_and_rays, exposure));

    float lumaNS = lumaN + lumaS;
    float lumaWE = lumaW + lumaE;
    float subpixRcpRange = 1.0 / max(lumaRange, 1e-5);
    float subpixNSWE = lumaNS + lumaWE;
    float edgeHorz1 = (-2.0 * lumaM) + lumaNS;
    float edgeVert1 = (-2.0 * lumaM) + lumaWE;

    float lumaNESE = lumaNE + lumaSE;
    float lumaNWNE = lumaNW + lumaNE;
    float edgeHorz2 = (-2.0 * lumaE) + lumaNESE;
    float edgeVert2 = (-2.0 * lumaN) + lumaNWNE;

    float lumaNWSW = lumaNW + lumaSW;
    float lumaSWSE = lumaSW + lumaSE;
    float edgeHorz4 = (abs(edgeHorz1) * 2.0) + abs(edgeHorz2);
    float edgeVert4 = (abs(edgeVert1) * 2.0) + abs(edgeVert2);
    float edgeHorz3 = (-2.0 * lumaW) + lumaNWSW;
    float edgeVert3 = (-2.0 * lumaS) + lumaSWSE;
    float edgeHorz = abs(edgeHorz3) + edgeHorz4;
    float edgeVert = abs(edgeVert3) + edgeVert4;

    bool horzSpan = (edgeHorz >= edgeVert);
    float subpixA = subpixNSWE * 2.0 + (lumaNWSW + lumaNESE);
    float lengthSign = horzSpan ? ts.y : ts.x;
    float luma1 = horzSpan ? lumaN : lumaW;
    float luma2 = horzSpan ? lumaS : lumaE;
    float gradient1 = luma1 - lumaM;
    float gradient2 = luma2 - lumaM;
    bool pair1 = abs(gradient1) >= abs(gradient2);
    float gradient = max(abs(gradient1), abs(gradient2));
    if (pair1) {
        lengthSign = -lengthSign;
    }

    float subpixC = clamp(abs((subpixA * (1.0 / 12.0)) - lumaM) * subpixRcpRange, 0.0, 1.0);
    float subpixD = ((-2.0 * subpixC) + 3.0) * (subpixC * subpixC);
    float subpixBlend = subpixD * subpixD * 0.46;

    vec2 posB = base_uv;
    if (!horzSpan) posB.x += lengthSign * 0.5;
    if (horzSpan)  posB.y += lengthSign * 0.5;

    vec2 offNP = horzSpan ? vec2(ts.x, 0.0) : vec2(0.0, ts.y);
    float lumaLocalAvg = pair1 ? (0.5 * (luma1 + lumaM)) : (0.5 * (luma2 + lumaM));
    float gradientScaled = gradient * 0.25;

    vec2 posN = posB - offNP;
    vec2 posP = posB + offNP;
    float lumaEndN = luma_srgb((uw_sub > 0.001)
        ? sample_ldr_uw(posN, bloom_val, exposure, uw_tint, uw_add, 0.0)
        : sample_ldr(posN, bloom_and_rays, exposure)) - lumaLocalAvg;
    float lumaEndP = luma_srgb((uw_sub > 0.001)
        ? sample_ldr_uw(posP, bloom_val, exposure, uw_tint, uw_add, 0.0)
        : sample_ldr(posP, bloom_and_rays, exposure)) - lumaLocalAvg;
    bool doneN = abs(lumaEndN) >= gradientScaled;
    bool doneP = abs(lumaEndP) >= gradientScaled;

    const float STEPS[3] = float[3](1.5, 2.0, 4.0);
    for (int i = 0; i < 3; ++i) {
        if (doneN && doneP) break;
        if (!doneN) {
            posN -= offNP * STEPS[i];
            lumaEndN = luma_srgb((uw_sub > 0.001)
                ? sample_ldr_uw(posN, bloom_val, exposure, uw_tint, uw_add, 0.0)
                : sample_ldr(posN, bloom_and_rays, exposure)) - lumaLocalAvg;
            doneN = abs(lumaEndN) >= gradientScaled;
        }
        if (!doneP) {
            posP += offNP * STEPS[i];
            lumaEndP = luma_srgb((uw_sub > 0.001)
                ? sample_ldr_uw(posP, bloom_val, exposure, uw_tint, uw_add, 0.0)
                : sample_ldr(posP, bloom_and_rays, exposure)) - lumaLocalAvg;
            doneP = abs(lumaEndP) >= gradientScaled;
        }
    }

    float dstN = horzSpan ? (base_uv.x - posN.x) : (base_uv.y - posN.y);
    float dstP = horzSpan ? (posP.x - base_uv.x) : (posP.y - base_uv.y);
    bool goodSpanN = (lumaEndN < 0.0) != ((lumaM - lumaLocalAvg) < 0.0);
    bool goodSpanP = (lumaEndP < 0.0) != ((lumaM - lumaLocalAvg) < 0.0);
    float spanLen = max(dstP + dstN, 1e-5);
    bool dirN = dstN < dstP;
    float dst = min(dstN, dstP);
    bool goodSpan = dirN ? goodSpanN : goodSpanP;
    float pixelOffset = goodSpan ? (0.5 - dst / spanLen) : 0.0;
    float finalOffset = max(pixelOffset, subpixBlend);

    vec2 finalUv = base_uv;
    if (!horzSpan) finalUv.x += finalOffset * lengthSign;
    if (horzSpan)  finalUv.y += finalOffset * lengthSign;

    vec3 aa_col = (uw_sub > 0.001)
        ? sample_ldr_uw(finalUv, bloom_val, exposure, uw_tint, uw_add, uw_sub)
        : sample_ldr(finalUv, bloom_and_rays, exposure);
    vec3 c_final = aa_col * vig;
    if (uw_vig_mix > 0.001) c_final = mix(c_final, uw_vig_col, uw_vig_mix);
    if (sil_alpha > 0.001) c_final = mix(c_final, sil_col, sil_alpha);
    out_color = vec4(c_final, 1.0);
}
