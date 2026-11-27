
#define SWEETS_BORDER_STOPS 8

uniform vec4 fill_stops[SWEETS_BORDER_STOPS];
uniform vec3 fill_linear_stops[SWEETS_BORDER_STOPS];
uniform vec3 fill_oklab_stops[SWEETS_BORDER_STOPS];
uniform float fill_count;
uniform vec2 fill_axis;
uniform vec2 fill_spaces;
uniform vec4 fill_monitor;

vec3 sweets_gradient_srgb(vec3 linear) {
    linear = clamp(linear, 0.0, 1.0);
    return mix(12.92 * linear, 1.055 * pow(linear, vec3(1.0 / 2.4)) - 0.055,
        step(vec3(0.0031308), linear));
}

vec3 sweets_gradient_oklab_to_linear(vec3 lab) {
    vec3 lms = mat3(
            1.0, 1.0, 1.0,
            0.3963377774, -0.1055613458, -0.0894841775,
            0.2158037573, -0.0638541728, -1.2914855480
        ) * lab;
    return mat3(
        4.0767416621, -1.2684380046, -0.0041960863,
        -3.3077115913, 2.6097574011, -0.7034186147,
        0.2309699292, -0.3413193965, 1.7076147010
    ) * (lms * lms * lms);
}

// The paint at `coords` inside a `size` rectangle: one colour, or an evenly
// spaced linear gradient travelling along `fill_axis`
vec4 sweets_border_fill(vec2 coords, vec2 size) {
    float segments = fill_count - 1.0;
    if (segments <= 0.0) {
        return fill_stops[0];
    }

    // Half the rectangle's extent projected onto the axis, so the first stop
    // lands on the corner the axis points away from and the last on the
    // corner it points at
    vec2 middle = size * 0.5;
    float reach = abs(middle.x * fill_axis.x) + abs(middle.y * fill_axis.y);
    float position = reach > 0.0
        ? (dot(coords - middle, fill_axis) + reach) / (2.0 * reach) : 0.0;
    if (fill_monitor.w > 0.0) {
        float monitor_position = dot(vec3(coords, 1.0), fill_monitor.xyz);
        position = mix(position, monitor_position, fill_monitor.w);
    }

    float scaled = clamp(position, 0.0, 1.0) * segments;
    vec4 color = fill_stops[0];
    bool use_linear = fill_spaces.x > 0.0;
    bool use_oklab = fill_spaces.y > 0.0;
    vec3 linear_rgb = use_linear ? fill_linear_stops[0] : vec3(0.0);
    vec3 oklab = use_oklab ? fill_oklab_stops[0] : vec3(0.0);
    for (int index = 0; index < SWEETS_BORDER_STOPS - 1; index++) {
        if (float(index) >= segments) {
            break;
        }
        float amount = clamp(scaled - float(index), 0.0, 1.0);
        color = mix(color, fill_stops[index + 1], amount);
        if (use_linear) {
            linear_rgb = mix(linear_rgb, fill_linear_stops[index + 1], amount);
        }
        if (use_oklab) {
            oklab = mix(oklab, fill_oklab_stops[index + 1], amount);
        }
    }
    if ((!use_linear && !use_oklab) || color.a <= 0.0) {
        return color;
    }

    // convert straight color, then restore the framebuffer's premultiplied alpha
    vec3 result = color.rgb * max(0.0, 1.0 - fill_spaces.x - fill_spaces.y);
    if (use_linear) {
        result += sweets_gradient_srgb(linear_rgb / color.a) * (color.a * fill_spaces.x);
    }
    if (use_oklab) {
        result += sweets_gradient_srgb(sweets_gradient_oklab_to_linear(oklab / color.a))
                * (color.a * fill_spaces.y);
    }
    return vec4(result, color.a);
}
