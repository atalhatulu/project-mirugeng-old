#version 460

layout(location = 0) in vec2 v_uv;

layout(set = 0, binding = 0) uniform sampler2D src_tex;
layout(set = 0, binding = 1) uniform sampler2D aux_tex;

layout(push_constant) uniform PostPush {
    vec4 params;     // x: mode (0=down, 1=blurH, 2=blurV, 3=final), y: exposure, z: bloom_str, w: threshold
    vec4 texel_fxaa; // x: 1/w, y: 1/h, z: fxaa_on, w: vignette_str
} pc;

layout(location = 0) out vec4 out_color;

vec3 aces_tonemap(vec3 x) {
    const float a = 2.51;
    const float b = 0.03;
    const float c = 2.43;
    const float d = 0.59;
    const float e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), 0.0, 1.0);
}

float luma_srgb(vec3 c) {
    return dot(c, vec3(0.299, 0.587, 0.114));
}

vec3 sample_ldr(vec2 uv, vec3 bloom_val, float exposure) {
    vec3 hdr = max(texture(src_tex, uv).rgb, vec3(0.0)) * exposure + bloom_val;
    vec3 tm = aces_tonemap(hdr);
    return pow(tm, vec3(1.0 / 2.2));
}

void main() {
    int mode = int(pc.params.x + 0.5);
    vec2 ts = pc.texel_fxaa.xy;

    if (mode == 0) {
        // 1/4 çözünürlüklü Bloom ön-filtreleme (4 bilinear örnek = 16 piksel kutu + yumuşak eşik)
        float exposure = pc.params.y;
        float thresh = pc.params.w;
        const float knee = 0.28;

        vec3 c0 = min(max(texture(src_tex, v_uv + vec2(-1.0, -1.0) * ts).rgb, vec3(0.0)), vec3(14.0));
        vec3 c1 = min(max(texture(src_tex, v_uv + vec2( 1.0, -1.0) * ts).rgb, vec3(0.0)), vec3(14.0));
        vec3 c2 = min(max(texture(src_tex, v_uv + vec2(-1.0,  1.0) * ts).rgb, vec3(0.0)), vec3(14.0));
        vec3 c3 = min(max(texture(src_tex, v_uv + vec2( 1.0,  1.0) * ts).rgb, vec3(0.0)), vec3(14.0));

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
        out_color = vec4(avg * clamp(weight, 0.0, 1.0), 1.0);
        return;
    }

    if (mode == 1 || mode == 2) {
        // Ayrılabilir 9-örnekli (5 bilinear) Gauss bulanıklaştırma
        vec2 dir = (mode == 1) ? vec2(ts.x, 0.0) : vec2(0.0, ts.y);
        vec3 sum = texture(src_tex, v_uv).rgb * 0.22702703;
        sum += texture(src_tex, v_uv + dir * 1.38461538).rgb * 0.31621622;
        sum += texture(src_tex, v_uv - dir * 1.38461538).rgb * 0.31621622;
        sum += texture(src_tex, v_uv + dir * 3.23076923).rgb * 0.07027027;
        sum += texture(src_tex, v_uv - dir * 3.23076923).rgb * 0.07027027;
        out_color = vec4(sum, 1.0);
        return;
    }

    // Mod 3: Lineer HDR + Bloom -> Auto-Exposure -> ACES Filmic + Gamma 2.2 -> FXAA
    float exposure = pc.params.y;
    float bloom_str = pc.params.z;
    vec3 bloom_val = max(texture(aux_tex, v_uv).rgb, vec3(0.0)) * bloom_str;
    vec3 rgbM = sample_ldr(v_uv, bloom_val, exposure);

    vec2 dv = v_uv - vec2(0.5);
    float vig = 1.0 - dot(dv, dv) * pc.texel_fxaa.w;

    if (pc.texel_fxaa.z < 0.5) {
        out_color = vec4(rgbM * vig, 1.0);
        return;
    }

    vec3 rgbN = sample_ldr(v_uv + vec2(0.0, -ts.y), bloom_val, exposure);
    vec3 rgbS = sample_ldr(v_uv + vec2(0.0,  ts.y), bloom_val, exposure);
    vec3 rgbW = sample_ldr(v_uv + vec2(-ts.x, 0.0), bloom_val, exposure);
    vec3 rgbE = sample_ldr(v_uv + vec2( ts.x, 0.0), bloom_val, exposure);

    float lumaM = luma_srgb(rgbM);
    float lumaN = luma_srgb(rgbN);
    float lumaS = luma_srgb(rgbS);
    float lumaW = luma_srgb(rgbW);
    float lumaE = luma_srgb(rgbE);

    float lumaMin = min(lumaM, min(min(lumaN, lumaS), min(lumaW, lumaE)));
    float lumaMax = max(lumaM, max(max(lumaN, lumaS), max(lumaW, lumaE)));
    float lumaRange = lumaMax - lumaMin;

    // Düz gökyüzü/arazi alanlarında erken çıkış (0 ekstra doku okuması)
    if (lumaRange < max(0.0312, lumaMax * 0.125)) {
        out_color = vec4(rgbM * vig, 1.0);
        return;
    }

    float lumaNW = luma_srgb(sample_ldr(v_uv + vec2(-ts.x, -ts.y), bloom_val, exposure));
    float lumaNE = luma_srgb(sample_ldr(v_uv + vec2( ts.x, -ts.y), bloom_val, exposure));
    float lumaSW = luma_srgb(sample_ldr(v_uv + vec2(-ts.x,  ts.y), bloom_val, exposure));
    float lumaSE = luma_srgb(sample_ldr(v_uv + vec2( ts.x,  ts.y), bloom_val, exposure));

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
    float subpixBlend = subpixD * subpixD * 0.68;

    vec2 posB = v_uv;
    if (!horzSpan) posB.x += lengthSign * 0.5;
    if (horzSpan)  posB.y += lengthSign * 0.5;

    vec2 offNP = horzSpan ? vec2(ts.x, 0.0) : vec2(0.0, ts.y);
    float lumaLocalAvg = pair1 ? (0.5 * (luma1 + lumaM)) : (0.5 * (luma2 + lumaM));
    float gradientScaled = gradient * 0.25;

    vec2 posN = posB - offNP;
    vec2 posP = posB + offNP;
    float lumaEndN = luma_srgb(sample_ldr(posN, bloom_val, exposure)) - lumaLocalAvg;
    float lumaEndP = luma_srgb(sample_ldr(posP, bloom_val, exposure)) - lumaLocalAvg;
    bool doneN = abs(lumaEndN) >= gradientScaled;
    bool doneP = abs(lumaEndP) >= gradientScaled;

    const float STEPS[3] = float[3](1.5, 2.0, 4.0);
    for (int i = 0; i < 3; ++i) {
        if (doneN && doneP) break;
        if (!doneN) {
            posN -= offNP * STEPS[i];
            lumaEndN = luma_srgb(sample_ldr(posN, bloom_val, exposure)) - lumaLocalAvg;
            doneN = abs(lumaEndN) >= gradientScaled;
        }
        if (!doneP) {
            posP += offNP * STEPS[i];
            lumaEndP = luma_srgb(sample_ldr(posP, bloom_val, exposure)) - lumaLocalAvg;
            doneP = abs(lumaEndP) >= gradientScaled;
        }
    }

    float dstN = horzSpan ? (v_uv.x - posN.x) : (v_uv.y - posN.y);
    float dstP = horzSpan ? (posP.x - v_uv.x) : (posP.y - v_uv.y);
    bool goodSpanN = (lumaEndN < 0.0) != ((lumaM - lumaLocalAvg) < 0.0);
    bool goodSpanP = (lumaEndP < 0.0) != ((lumaM - lumaLocalAvg) < 0.0);
    float spanLen = max(dstP + dstN, 1e-5);
    bool dirN = dstN < dstP;
    float dst = min(dstN, dstP);
    bool goodSpan = dirN ? goodSpanN : goodSpanP;
    float pixelOffset = goodSpan ? (0.5 - dst / spanLen) : 0.0;
    float finalOffset = max(pixelOffset, subpixBlend);

    vec2 finalUv = v_uv;
    if (!horzSpan) finalUv.x += finalOffset * lengthSign;
    if (horzSpan)  finalUv.y += finalOffset * lengthSign;

    vec3 aa_col = sample_ldr(finalUv, bloom_val, exposure);
    out_color = vec4(aa_col * vig, 1.0);
}
