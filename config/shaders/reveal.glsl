// Wipe the window in from the left as it opens, and back out as it closes.
//
// Copy this file next to your sweets.lua, then:
//   window_open = { type = "shader", shader = "shaders/reveal.glsl" },
//   window_close = { type = "shader", shader = "shaders/reveal.glsl" },

vec4 sweets_window(vec2 coords) {
    float edge = mix(-0.05, 1.05, sweets_visibility);
    float mask = 1.0 - smoothstep(edge - 0.05, edge, coords.x);
    return sweets_sample(coords) * mask;
}
