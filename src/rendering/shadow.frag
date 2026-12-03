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
uniform vec4 corner_radius;
uniform vec2 hole_offset;
uniform vec2 hole_size;
uniform vec4 hole_radius;
uniform float reach;
uniform float power;
float sweets_shadow_falloff(vec2 point, vec2 size, vec4 radius, float reach, float power);
float sweets_rounding_alpha(vec2 coords, vec2 size, vec4 corner_radius);
vec4 sweets_border_fill(vec2 coords, vec2 size);

void main() {
    vec2 shape = v_coords * element_size + shape_offset;
    float falloff = sweets_shadow_falloff(shape, shape_size, corner_radius, reach, power);

    vec2 hole = shape - hole_offset;
    if (0.0 <= hole.x && hole.x <= hole_size.x
            && 0.0 <= hole.y && hole.y <= hole_size.y) {
        falloff *= 1.0 - sweets_rounding_alpha(hole, hole_size, hole_radius);
    }

    vec4 color = sweets_border_fill(shape, shape_size) * falloff * alpha;
#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
#endif
    gl_FragColor = color;
}
