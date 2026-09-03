
#define SWEETS_BORDER_STOPS 8

uniform vec4 fill_stops[SWEETS_BORDER_STOPS];
uniform float fill_count;
uniform vec2 fill_axis;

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
        ? (dot(coords - middle, fill_axis) + reach) / (2.0 * reach)
        : 0.0;

    float scaled = clamp(position, 0.0, 1.0) * segments;
    vec4 color = fill_stops[0];
    for (int index = 0; index < SWEETS_BORDER_STOPS - 1; index++) {
        if (float(index) >= segments) {
            break;
        }
        color = mix(color, fill_stops[index + 1], clamp(scaled - float(index), 0.0, 1.0));
    }
    return color;
}
