#version 100

//_DEFINES_

precision highp float;
uniform float alpha;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

uniform float sweets_scale;
uniform vec2 element_size;
uniform vec2 shape_offset;
uniform vec2 shape_size;
uniform vec4 outer_radius;
uniform float border_width;
uniform vec4 fill_color;

float sweets_rounding_alpha(vec2 coords, vec2 size, vec4 corner_radius);

void main() {
    vec2 shape = v_coords * element_size + shape_offset;
    float ring_alpha = sweets_rounding_alpha(shape, shape_size, outer_radius);

    // Adapted from niri's border ring shader (GPL-3.0-or-later)
    vec2 inner = shape - vec2(border_width);
    vec2 inner_size = shape_size - vec2(border_width * 2.0);
    if (0.0 <= inner.x && inner.x <= inner_size.x
            && 0.0 <= inner.y && inner.y <= inner_size.y) {
        vec4 inner_radius = max(outer_radius - vec4(border_width), 0.0);
        ring_alpha *= 1.0 - sweets_rounding_alpha(inner, inner_size, inner_radius);
    }

    vec4 color = fill_color * ring_alpha * alpha;
#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
#endif
    gl_FragColor = color;
}
