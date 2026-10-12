
void main() {
    vec2 coords = v_coords * sweets_area_to_window.xy + sweets_area_to_window.zw;
    vec4 color = sweets_window(coords) * alpha;

#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
#endif

    gl_FragColor = color;
}
