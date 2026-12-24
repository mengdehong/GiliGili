//!HOOK LUMA
//!BIND HOOKED
//!COMPONENTS 1

vec4 hook() {
    vec4 crossY = pow(max(vec4(HOOKED_texOff(vec2(-1, 0)).r, HOOKED_texOff(vec2(1, 0)).r,
                               HOOKED_texOff(vec2(0, -1)).r, HOOKED_texOff(vec2(0, 1)).r), 0.0), vec4(2.4));
    vec4 corners = pow(max(vec4(HOOKED_texOff(vec2(-1, -1)).r, HOOKED_texOff(vec2(1, -1)).r,
                                HOOKED_texOff(vec2(-1, 1)).r, HOOKED_texOff(vec2(1, 1)).r), 0.0), vec4(2.4));
    float y = pow(max(HOOKED_tex(HOOKED_pos).r, 0.0), 2.4);
    vec2 lo = min(crossY.xy, crossY.zw);
    vec2 hi = max(crossY.xy, crossY.zw);
    float low = min(y, min(lo.x, lo.y));
    float high = max(y, max(hi.x, hi.y));
    lo = min(corners.xy, corners.zw);
    hi = max(corners.xy, corners.zw);
    low += min(low, min(lo.x, lo.y));
    high += max(high, max(hi.x, hi.y));
    float weight = -0.125 * sqrt(clamp(min(low, 2.0 - high) / max(high, 1e-8), 0.0, 1.0));
    float result = (y + weight * dot(crossY, vec4(1.0))) / (1.0 + 4.0 * weight);
    return vec4(pow(clamp(result, 0.0, 1.0), 1.0 / 2.4), 0.0, 0.0, 1.0);
}
