uniform float color_tf;
uniform float color_power;
uniform float color_scale;
uniform float color_max;
uniform mat3 color_matrix;
uniform float color_sdr;

// SMPTE ST 2084, decoded to luminance / 10000 cd/m²
vec3 sweets_pq_decode(vec3 code) {
    const float m1 = 2610.0 / 16384.0;
    const float m2 = 2523.0 / 4096.0 * 128.0;
    const float c1 = 3424.0 / 4096.0;
    const float c2 = 2413.0 / 4096.0 * 32.0;
    const float c3 = 2392.0 / 4096.0 * 32.0;
    vec3 power = pow(clamp(code, 0.0, 1.0), vec3(1.0 / m2));
    return pow(max(power - vec3(c1), 0.0) / (vec3(c2) - c3 * power), vec3(1.0 / m1));
}

// premultiplied in and out: decode, put reference white at 1.0, convert to
// BT.709 and encode as extended gamma 2.2, the scene's own encoding
vec4 sweets_convert(vec4 color) {
    if (color.a <= 0.0) {
        return vec4(0.0);
    }
    vec3 signal = color.rgb / color.a;
    vec3 linear;
    if (color_tf < 0.5) {
        linear = sign(signal) * pow(abs(signal), vec3(color_power));
    } else if (color_tf < 1.5) {
        linear = signal;
    } else {
        linear = sweets_pq_decode(signal);
    }
    linear = color_matrix * min(linear * color_scale, vec3(color_max));
    if (color_sdr > 0.5) {
        linear = clamp(linear, 0.0, 1.0);
    }
    return vec4(sign(linear) * pow(abs(linear), vec3(1.0 / 2.2)) * color.a, color.a);
}
