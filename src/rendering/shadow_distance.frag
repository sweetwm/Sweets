// The signed distance from the rounded box of `size` with `corner_radius`,
// negative inside it. The corner quadrants are selected exactly as
// `sweets_rounding_alpha` selects them, so a shadow and the window casting it
// agree about where their shared shape's corners are.
float sweets_rounded_box_distance(vec2 coords, vec2 size, vec4 corner_radius) {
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
        // Outside every corner quadrant the nearest point on the box lies on
        // an edge, so the distance is the larger of the two axis overhangs
        vec2 overhang = max(-coords, coords - size);
        return max(overhang.x, overhang.y);
    }

    return distance(coords, center) - radius;
}

float sweets_shadow_falloff(vec2 point, vec2 size, vec4 radius, float reach, float power) {
    float dist = sweets_rounded_box_distance(point, size, radius);
    if (reach <= 0.0) {
        return 1.0 - smoothstep(-0.5, 0.5, dist);
    }
    return pow(clamp(1.0 - dist / reach, 0.0, 1.0), power);
}
