#version 100
//_DEFINES_
#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif
precision highp float;
// a lowp default sampler would clip the FP16 scene's extended values
#if defined(EXTERNAL)
uniform highp samplerExternalOES tex;
#else
uniform highp sampler2D tex;
#endif
uniform float alpha;
uniform float sdr_white;
uniform mat3 to_bt2020;
varying vec2 v_coords;

// SMPTE ST 2084
const float m1 = 2610.0 / 16384.0;
const float m2 = 2523.0 / 4096.0 * 128.0;
const float c1 = 3424.0 / 4096.0;
const float c2 = 2413.0 / 4096.0 * 32.0;
const float c3 = 2392.0 / 4096.0 * 32.0;

void main() {
    // extended gamma 2.2 relative to SDR white, BT.709 primaries
    vec3 extended = texture2D(tex, v_coords).rgb;
    vec3 linear = sign(extended) * pow(abs(extended), vec3(2.2));
    vec3 luminance = clamp((to_bt2020 * linear) * sdr_white / 10000.0, 0.0, 1.0);
    vec3 power = pow(luminance, vec3(m1));
    vec3 pq = pow((vec3(c1) + c2 * power) / (vec3(1.0) + c3 * power), vec3(m2));
    gl_FragColor = vec4(pq, 1.0) * alpha;
}
