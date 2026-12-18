#version 100

//_DEFINES_

precision highp float;
uniform sampler2D tex;
uniform float alpha;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

uniform vec2 source_texture_size;
uniform vec2 source_origin;
uniform vec2 source_to_element_scale;
uniform vec2 shape_offset;
uniform vec2 shape_size;
uniform vec4 corner_radius;
uniform vec2 clip_offset;
uniform vec2 clip_size;
uniform vec4 clip_radius;
uniform float sweets_scale;
uniform float foreground_border_alpha;
uniform float noise;
uniform float saturation;
uniform float brightness;
uniform float contrast;
uniform float color_enabled;
uniform sampler2D alpha_mask;
uniform float alpha_mask_enabled;
uniform vec2 alpha_mask_size;
uniform vec3 alpha_mask_mapping;
uniform float blur_ignore_alpha;

float sweets_rounding_alpha(vec2 coords, vec2 size, vec4 corner_radius);
float sweets_coverage_behind_border(float coverage, float border_alpha);

float sweets_noise(vec2 point) {
    vec3 value = fract(vec3(point.xyx) * 0.1031);
    value += dot(value, value.yzx + 33.33);
    return fract((value.x + value.y) * value.z);
}

void main() {
    vec2 point = (v_coords * source_texture_size - source_origin) * source_to_element_scale;
    vec2 local = point - shape_offset;
    if (local.x < 0.0 || local.y < 0.0 || local.x > shape_size.x || local.y > shape_size.y) {
        gl_FragColor = vec4(0.0);
        return;
    }

    vec4 color = texture2D(tex, v_coords);
    if (alpha_mask_enabled == 1.0) {
        vec2 mask_point = point * alpha_mask_mapping.z + alpha_mask_mapping.xy;
        if (any(lessThan(mask_point, vec2(0.0))) || any(greaterThanEqual(mask_point, alpha_mask_size))) {
            gl_FragColor = vec4(0.0);
            return;
        }
        float owner_alpha = texture2D(alpha_mask, mask_point / alpha_mask_size).a;
        if (owner_alpha <= blur_ignore_alpha) {
            gl_FragColor = vec4(0.0);
            return;
        }
    }
    float mask = sweets_rounding_alpha(local, shape_size, corner_radius);
    vec2 clip_local = point - clip_offset;
    if (clip_local.x < 0.0 || clip_local.y < 0.0 || clip_local.x > clip_size.x || clip_local.y > clip_size.y) {
        gl_FragColor = vec4(0.0);
        return;
    }
    mask *= sweets_rounding_alpha(clip_local, clip_size, clip_radius);
    mask = sweets_coverage_behind_border(mask, foreground_border_alpha);
    // every step is linear in the colour, so it applies to premultiplied
    // values directly with half alpha as mid-grey
    if (color_enabled == 1.0 && color.a > 0.0) {
        vec3 rgb = (color.rgb - vec3(0.5 * color.a)) * contrast + vec3(0.5 * color.a);
        float luma = dot(rgb, vec3(0.2126, 0.7152, 0.0722));
        rgb = mix(vec3(luma), rgb, saturation) * brightness;
        color.rgb = clamp(rgb, vec3(0.0), vec3(color.a));
    }
    if (noise > 0.0 && color.a > 0.0) {
        float delta = (sweets_noise(point) - 0.5) * noise * color.a;
        color.rgb = clamp(color.rgb + vec3(delta), vec3(0.0), vec3(color.a));
    }
    color *= mask * alpha;

#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
#endif
    gl_FragColor = color;
}
