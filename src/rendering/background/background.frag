//_DEFINES_
precision highp float;
uniform float alpha;
varying vec2 v_coords;
uniform float base_mode;
uniform vec4 top_left;
uniform vec4 top_right;
uniform vec4 bottom_left;
uniform vec4 bottom_right;
uniform vec3 radial_geometry;
uniform vec2 output_size;
uniform vec2 physical_size;
uniform float blob_count;
uniform vec4 blob_color[8];
uniform vec3 blob_geometry[8];

float distance_from(vec3 geometry) {
    vec2 delta = (v_coords - geometry.xy) * output_size;
    return length(delta) / (0.5 * min(output_size.x, output_size.y) * geometry.z);
}

void main() {
    vec4 color = top_left;
    if (base_mode > 1.5) {
        color = mix(top_left, top_right, clamp(distance_from(radial_geometry), 0.0, 1.0));
    } else if (base_mode > 0.5) {
        color = mix(mix(top_left, top_right, v_coords.x),
                    mix(bottom_left, bottom_right, v_coords.x), v_coords.y);
    }
    for (int i = 0; i < 8; i++) {
        if (float(i) >= blob_count) break;
        float coverage = 1.0 - smoothstep(0.0, 1.0, distance_from(blob_geometry[i]));
        vec4 blob = blob_color[i] * coverage;
        color = blob + color * (1.0 - blob.a);
    }
    vec2 pixel = floor(v_coords * physical_size);
    float noise = fract(52.9829189 * fract(dot(pixel, vec2(0.06711056, 0.00583715)))) - 0.5;
    color.rgb = clamp(color.rgb + noise / 255.0, 0.0, 1.0);
    gl_FragColor = color * alpha;
}
