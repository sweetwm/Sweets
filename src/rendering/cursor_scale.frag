#version 100

//_DEFINES_

#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif

precision highp float;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif

uniform float alpha;
uniform vec2 cursor_texture_size;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

float cubic_weight(float value) {
    float distance = abs(value);
    if (distance <= 1.0) {
        return 1.5 * distance * distance * distance
            - 2.5 * distance * distance + 1.0;
    }
    if (distance < 2.0) {
        return -0.5 * distance * distance * distance
            + 2.5 * distance * distance - 4.0 * distance + 2.0;
    }
    return 0.0;
}

void main() {
    vec2 source = v_coords * cursor_texture_size - vec2(0.5);
    vec2 base = floor(source);
    vec2 fraction = source - base;
    vec4 color = vec4(0.0);

    for (int y = -1; y <= 2; y++) {
        for (int x = -1; x <= 2; x++) {
            vec2 offset = vec2(float(x), float(y));
            vec2 sample_coords = (base + offset + vec2(0.5)) / cursor_texture_size;
            float weight = cubic_weight(float(x) - fraction.x)
                * cubic_weight(float(y) - fraction.y);
            color += texture2D(tex, sample_coords) * weight;
        }
    }

#if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0);
#else
    color = clamp(color, 0.0, 1.0);
    color.rgb = min(color.rgb, vec3(color.a));
#endif

    color *= alpha;

#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
#endif

    gl_FragColor = color;
}
