// Ortak Kuzey/Alp atmosfer ve aurora fonksiyonları (sky_hud.frag & voxel_mesh.frag paylaşır)
#ifndef MIRUGENG_COMMON_ATMO_GLSL
#define MIRUGENG_COMMON_ATMO_GLSL

float atmo_hash21(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

float atmo_noise2(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    float a = atmo_hash21(i);
    float b = atmo_hash21(i + vec2(1.0, 0.0));
    float c = atmo_hash21(i + vec2(0.0, 1.0));
    float d = atmo_hash21(i + vec2(1.0, 1.0));
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

// Nordik Aurora Borealis: kuzeyde (-Z) yüksekte, yavaşça dalgalanan, saydam zümrüt-turkuaz -> mor-mavi şerit
vec3 aurora_ribbon(vec3 rd, float time) {
    if (rd.y < 0.04) {
        return vec3(0.0);
    }
    float t = 1.0 / (rd.y + 0.18);
    vec2 q = rd.xz * t;
    float wave = sin(q.x * 0.55 + time * 0.07) * 0.55 + sin(q.x * 1.30 - time * 0.11) * 0.22
               + (atmo_noise2(vec2(q.x * 0.35 + time * 0.03, 1.7)) - 0.5) * 0.9;
    float d = q.y + 2.3 + wave;
    float band = exp(-d * d * 0.85);
    float rays = 0.55 + 0.45 * atmo_noise2(vec2(q.x * 3.4 + time * 0.05, d * 0.7));
    float h_t = clamp(d * 0.5 + 0.5, 0.0, 1.0);
    vec3 col = mix(vec3(0.10, 0.95, 0.62), vec3(0.12, 0.62, 0.85), smoothstep(0.0, 0.55, h_t));
    col = mix(col, vec3(0.45, 0.38, 0.95), smoothstep(0.55, 1.0, h_t));
    float fade = smoothstep(0.04, 0.30, rd.y) * (1.0 - smoothstep(0.78, 1.0, rd.y));
    float pulse = 0.82 + 0.18 * sin(time * 0.23 + q.x * 0.4);
    return col * band * rays * fade * pulse * 0.075;
}

#endif
