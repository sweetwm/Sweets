// Dissolve the window in and out through small blocks of noise. Each window
// gets its own pattern, and it closes through the same one.
//
// Copy this file next to your sweets.lua, then:
//   window_open = { type = "shader", shader = "shaders/dissolve.glsl" },
//   window_close = { type = "shader", shader = "shaders/dissolve.glsl" },

const float BLOCK = 6.0;
const float SOFTNESS = 0.08;

float noise(vec2 cell) {
    return fract(sin(dot(cell + sweets_seed * 17.0, vec2(12.9898, 78.233))) * 43758.5453);
}

vec4 sweets_window(vec2 coords) {
    float threshold = noise(floor(coords * sweets_size / BLOCK));
    float mask = clamp((sweets_visibility * (1.0 + SOFTNESS) - threshold) / SOFTNESS, 0.0, 1.0);
    return sweets_sample(coords) * mask;
}
