#version 460

layout(location = 0) in vec2 v_uv;

layout(set = 0, binding = 0) uniform SceneUBO {
    mat4 view_proj;
    mat4 inv_view_proj;
    vec4 cam_pos_time;
    vec4 sun_dir_hud;
    vec4 screen_params;
} scene;

layout(set = 0, binding = 1) uniform usampler2D hud_tex;

layout(push_constant) uniform SkyPC {
    vec4 mode; // x: 0 = sky, 1 = hud overlay
} pc;

layout(location = 0) out vec4 out_color;

vec3 hud_palette(uint idx) {
    if (idx == 1u) return vec3(0.05, 0.08, 0.11); // HUD_BG
    if (idx == 2u) return vec3(0.95, 0.97, 0.99); // HUD_WHITE
    if (idx == 3u) return vec3(0.98, 0.82, 0.30); // HUD_GOLD
    if (idx == 4u) return vec3(0.32, 0.86, 0.48); // HUD_GREEN
    if (idx == 5u) return vec3(0.32, 0.84, 0.94); // HUD_CYAN
    if (idx == 6u) return vec3(0.94, 0.34, 0.30); // HUD_RED
    if (idx == 7u) return vec3(0.18, 0.24, 0.30); // HUD_BORDER
    if (idx == 8u) return vec3(0.10, 0.14, 0.19); // HUD_HEADER
    if (idx == 9u) return vec3(0.62, 0.68, 0.74); // HUD_MUTED
    return vec3(0.95, 0.97, 0.99);
}

void main() {
    if (pc.mode.x > 0.5) {
        // Ortada küçük temiz beyaz nokta nişangah (Lay of the Land tarzı)
        vec2 px = gl_FragCoord.xy;
        vec2 center = scene.screen_params.xy * 0.5;
        float d_center = length(px - center);
        if (d_center < 2.2) {
            out_color = vec4(1.0, 1.0, 1.0, 0.88);
            return;
        }
        // F3 açık ise sol üstte hafif 1-2 satır telemetri
        if (scene.sun_dir_hud.w > 0.5) {
            ivec2 hp = ivec2(px / 1.5);
            if (hp.x >= 0 && hp.x < 512 && hp.y >= 0 && hp.y < 64) {
                uint c = texelFetch(hud_tex, hp, 0).r;
                if (c > 0u) {
                    float a = (c == 1u) ? 0.72 : 0.96;
                    out_color = vec4(hud_palette(c), a);
                    return;
                }
            }
        }
        discard;
    }

    // Ferah gündüz gökyüzü + sakin turkuaz ufuk kuşağı + güneş diski
    vec2 ndc = v_uv * 2.0 - 1.0;
    vec4 p = scene.inv_view_proj * vec4(ndc, 0.5, 1.0);
    vec3 rd = normalize(p.xyz / p.w);
    vec3 sun_dir = normalize(scene.sun_dir_hud.xyz);

    float up = clamp(rd.y, 0.0, 1.0);
    vec3 zenith = vec3(0.24, 0.50, 0.82);
    vec3 horizon = vec3(0.68, 0.86, 0.93);
    vec3 sea_hor = vec3(0.32, 0.66, 0.78);
    vec3 sky = mix(horizon, zenith, pow(up, 0.55));
    if (rd.y < 0.0) {
        sky = mix(horizon, sea_hor, smoothstep(0.0, -0.18, rd.y));
    }

    // Yumuşak güneş halesi ve diski
    float mu = max(dot(rd, sun_dir), 0.0);
    sky += vec3(1.0, 0.94, 0.78) * (pow(mu, 12.0) * 0.16 + smoothstep(0.9985, 0.9994, mu) * 1.4);

    out_color = vec4(clamp(sky, 0.0, 1.0), 1.0);
}
