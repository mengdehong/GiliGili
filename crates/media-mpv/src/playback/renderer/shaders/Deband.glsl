//!HOOK LUMA
//!HOOK CHROMA
//!BIND HOOKED

vec4 hook() {
    uvec2 p = uvec2(HOOKED_pos * HOOKED_size);
    uint seed = (p.x * 1664525u + p.y * 1013904223u);
    seed = (seed ^ (seed >> 16u)) * 2246822519u;
    float angle = float(seed & 65535u) * (6.2831853 / 65536.0);
    vec2 d = round(vec2(cos(angle), sin(angle)) * (float(seed >> 16u) / 4096.0)) * HOOKED_pt;
    vec4 center = HOOKED_tex(HOOKED_pos);
    vec4 avg = (HOOKED_tex(HOOKED_pos + d) + HOOKED_tex(HOOKED_pos - d)
              + HOOKED_tex(HOOKED_pos + vec2(d.x, -d.y)) + HOOKED_tex(HOOKED_pos - vec2(d.x, -d.y))) * 0.25;
    return mix(avg, center, greaterThan(abs(center - avg), vec4(0.0015)));
}
