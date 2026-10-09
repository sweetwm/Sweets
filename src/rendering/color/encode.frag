#version 100
//_DEFINES_
#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif
precision highp float;
#if defined(EXTERNAL)
uniform highp samplerExternalOES tex;
#else
uniform highp sampler2D tex;
#endif
uniform float alpha;
uniform float sdr_white;
uniform mat3 to_bt2020;
uniform vec3 pq_m1_m2_c1;
uniform vec2 pq_c2_c3;
varying vec2 v_coords;

void main() {
    vec3 extended = texture2D(tex, v_coords).rgb;
    vec3 linear = sign(extended) * pow(abs(extended), vec3(2.2));
    vec3 luminance = clamp((to_bt2020 * linear) * sdr_white / 10000.0, 0.0, 1.0);
    vec3 power = pow(luminance, vec3(pq_m1_m2_c1.x));
    vec3 pq = pow((vec3(pq_m1_m2_c1.z) + pq_c2_c3.x * power) /
                  (vec3(1.0) + pq_c2_c3.y * power), vec3(pq_m1_m2_c1.y));
    gl_FragColor = vec4(pq, 1.0) * alpha;
}
