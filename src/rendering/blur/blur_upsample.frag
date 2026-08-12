#version 100

//_DEFINES_

precision highp float;
varying vec2 v_coords;
uniform sampler2D tex;
uniform vec2 half_pixel;
uniform float offset;
uniform vec4 sample_bounds;
uniform float alpha;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

vec4 sample_source(vec2 coords) {
    return texture2D(tex, clamp(coords, sample_bounds.xy, sample_bounds.zw));
}

void main() {
    vec4 sum = sample_source(v_coords + vec2(-half_pixel.x * 2.0, 0.0) * offset);
    sum += sample_source(v_coords + vec2(-half_pixel.x, half_pixel.y) * offset) * 2.0;
    sum += sample_source(v_coords + vec2(0.0, half_pixel.y * 2.0) * offset);
    sum += sample_source(v_coords + vec2(half_pixel.x, half_pixel.y) * offset) * 2.0;
    sum += sample_source(v_coords + vec2(half_pixel.x * 2.0, 0.0) * offset);
    sum += sample_source(v_coords + vec2(half_pixel.x, -half_pixel.y) * offset) * 2.0;
    sum += sample_source(v_coords + vec2(0.0, -half_pixel.y * 2.0) * offset);
    sum += sample_source(v_coords + vec2(-half_pixel.x, -half_pixel.y) * offset) * 2.0;
    gl_FragColor = sum / 12.0;
}
