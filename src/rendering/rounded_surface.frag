#version 100

//_DEFINES_

#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif

precision highp float;
#if defined(SWEETS_COLOR_CONVERT) && defined(EXTERNAL)
uniform highp samplerExternalOES tex;
#elif defined(SWEETS_COLOR_CONVERT)
uniform highp sampler2D tex;
#elif defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif

uniform float alpha;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

uniform float sweets_scale;
uniform float foreground_border_alpha;
uniform vec2 shape_size;
uniform vec4 corner_radius;
uniform mat3 input_to_shape;
uniform vec2 shadow_offset;
uniform vec2 shadow_size;
uniform vec4 shadow_radius;
uniform vec2 shadow_falloff;
uniform vec4 shadow_color;

float sweets_rounding_alpha(vec2 coords, vec2 size, vec4 corner_radius);
float sweets_coverage_behind_border(float coverage, float border_alpha);
float sweets_shadow_falloff(vec2 point, vec2 size, vec4 radius, float reach, float power);
#if defined(SWEETS_COLOR_CONVERT)
vec4 sweets_convert(vec4 color);
#endif

void main() {
    vec3 shape = input_to_shape * vec3(v_coords, 1.0);
    vec4 color = texture2D(tex, v_coords);
#if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0);
#endif
#if defined(SWEETS_COLOR_CONVERT)
    color = sweets_convert(color);
#endif

    color *= alpha;
    if (shape.x < 0.0 || 1.0 < shape.x || shape.y < 0.0 || 1.0 < shape.y) {
        color = vec4(0.0);
    } else {
        float coverage = sweets_rounding_alpha(shape.xy * shape_size, shape_size, corner_radius);
        color *= sweets_coverage_behind_border(coverage, foreground_border_alpha);
        if (shadow_color.a > 0.0 && coverage > 0.0 && coverage < 1.0) {
            vec2 point = shape.xy * shape_size + shadow_offset;
            float falloff = sweets_shadow_falloff(
                point, shadow_size, shadow_radius, shadow_falloff.x, shadow_falloff.y);
            vec4 shadow = shadow_color * falloff * (1.0 - coverage);
            // Source-over must leave the exterior share of the shadow intact.
            color.a = min(color.a / max(1.0 - shadow.a, 0.000001), 1.0);
            color.rgb += shadow.rgb * color.a;
        }
    }

#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
#endif
    gl_FragColor = color;
}
