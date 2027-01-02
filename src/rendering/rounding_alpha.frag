// Adapted from niri's rounded-corner shader (GPL-3.0-or-later).
float sweets_rounding_alpha(vec2 coords, vec2 size, vec4 corner_radius) {
    vec2 center;
    float radius;

    if (coords.x < corner_radius.x && coords.y < corner_radius.x) {
        radius = corner_radius.x;
        center = vec2(radius, radius);
    } else if (size.x - corner_radius.y < coords.x && coords.y < corner_radius.y) {
        radius = corner_radius.y;
        center = vec2(size.x - radius, radius);
    } else if (size.x - corner_radius.z < coords.x && size.y - corner_radius.z < coords.y) {
        radius = corner_radius.z;
        center = vec2(size.x - radius, size.y - radius);
    } else if (coords.x < corner_radius.w && size.y - corner_radius.w < coords.y) {
        radius = corner_radius.w;
        center = vec2(radius, size.y - radius);
    } else {
        return 1.0;
    }

    float dist = distance(coords, center);
    float t = clamp((dist - radius) * sweets_scale + 0.5, 0.0, 1.0);
    return 1.0 - t * t * (3.0 - 2.0 * t);
}

// How much of a ring or shadow is left beside the hole in its middle.
// The overview can put the hole's edge on the centre of a pixel, where rounding
// would pick a side by how the damage is split. Such a pixel stays painted.
float sweets_outside_hole(vec2 coords, vec2 size, vec4 corner_radius) {
    vec2 inside = min(coords, size - coords);
    return min(inside.x, inside.y) < 0.01
        ? 1.0 : 1.0 - sweets_rounding_alpha(coords, size, corner_radius);
}

float sweets_coverage_behind_border(float coverage, float border_alpha) {
    if (border_alpha == 0.0 || coverage == 0.0 || coverage == 1.0)
        return coverage;
    if (border_alpha == 1.0)
        return 1.0;
    // the foreground ring transmits this fraction of the content drawn below it
    return coverage / (1.0 - border_alpha * (1.0 - coverage));
}
