#version 460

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
    vec4 weather_params; // x: rain, y: snow, z: wetness, w: snow_cover
    vec4 wind_params;    // x: wind_x, y: wind_z, z: precip_time, w: lightning_flash
} scene;

layout(push_constant) uniform WeatherPush {
    vec4 origin_scale;
    uvec4 cascade_pad; // x: 0 = yagmur, 1 = kar
} pc;

layout(location = 0) out vec2 v_uv;
layout(location = 1) out float v_alpha;
layout(location = 2) flat out uint v_kind;

float hash11(uint n) {
    n = (n ^ 61u) ^ (n >> 16u);
    n *= 9u;
    n = n ^ (n >> 4u);
    n *= 0x27d4eb2du;
    n = n ^ (n >> 15u);
    return float(n) / 4294967295.0;
}

void main() {
    uint kind = pc.cascade_pad.x;
    v_kind = kind;
    float intensity = (kind == 0u) ? scene.weather_params.x : scene.weather_params.y;
    vec3 cam_pos = scene.cam_pos_time.xyz;

    // Su altındayken veya yağış yoksa ekran dışı at
    bool cam_in_water = (cam_pos.y < 64.0) || (scene.planet_seed_params.w < -0.5);
    if (intensity <= 0.02 || cam_in_water) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        v_uv = vec2(0.0);
        v_alpha = 0.0;
        return;
    }

    uint id = uint(gl_InstanceIndex);
    float r0 = hash11(id * 3u + 1u);
    float r1 = hash11(id * 3u + 2u);
    float r2 = hash11(id * 3u + 3u);
    float r3 = hash11(id * 7u + 13u);

    // Yoğunluğa göre aktif parçacık oranını yumuşakça kırp
    if (r3 > intensity) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        v_uv = vec2(0.0);
        v_alpha = 0.0;
        return;
    }

    vec3 box = (kind == 0u) ? vec3(32.0, 22.0, 32.0) : vec3(34.0, 20.0, 34.0);
    float t = scene.wind_params.z;
    vec2 wind = scene.wind_params.xy;

    vec3 vel;
    vec3 base_pos = vec3(r0, r1, r2) * box;
    if (kind == 0u) {
        // Yağmur: hızlı düşüş + rüzgar eğimi
        vel = vec3(wind.x * 0.65, -24.0 - r3 * 6.0, wind.y * 0.65);
    } else {
        // Kar: yavaş süzülüş + sinüzoidal salınım
        float sway_x = sin(t * (1.2 + r3 * 0.8) + r0 * 12.0) * 0.75;
        float sway_z = cos(t * (1.0 + r2 * 0.7) + r1 * 12.0) * 0.75;
        vel = vec3(wind.x * 0.45 + sway_x, -2.1 - r3 * 1.1, wind.y * 0.45 + sway_z);
    }

    // Kamera etrafında toroidal sarmal (kamera-göreli koordinat!)
    vec3 world_offset = base_pos + vel * t;
    vec3 rel_pos = mod(world_offset - cam_pos + box * 0.5, box) - box * 0.5;

    // Okyanus seviyesinin altına yağmur/kar damlası düşürme
    if (cam_pos.y > 64.0 && cam_pos.y + rel_pos.y < 64.05) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        v_uv = vec2(0.0);
        v_alpha = 0.0;
        return;
    }

    const vec2 QUAD[6] = vec2[6](
        vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0),
        vec2(-1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)
    );
    vec2 q = QUAD[gl_VertexIndex % 6];
    v_uv = q * 0.5 + 0.5;

    // Kamera-göreli billboard eksenleri
    vec3 view_dir = normalize(rel_pos);
    vec3 right_axis = normalize(cross(vec3(0.0, 1.0, 0.0), view_dir));
    if (length(right_axis) < 0.001) {
        right_axis = vec3(1.0, 0.0, 0.0);
    }

    vec3 up_axis;
    float half_w;
    float half_h;
    if (kind == 0u) {
        up_axis = normalize(-vel);
        half_w = 0.011;
        half_h = 0.28 + r3 * 0.16;
    } else {
        up_axis = normalize(cross(view_dir, right_axis));
        float sz = 0.038 + r3 * 0.032;
        half_w = sz;
        half_h = sz;
    }

    vec3 v_rel = rel_pos + right_axis * (q.x * half_w) + up_axis * (q.y * half_h);
    float dist = length(rel_pos);
    float dist_fade = (1.0 - smoothstep(10.0, 17.0, dist)) * smoothstep(0.65, 1.6, dist);
    v_alpha = dist_fade * clamp(intensity, 0.0, 1.0);

    gl_Position = scene.view_proj * vec4(v_rel, 1.0);
}
