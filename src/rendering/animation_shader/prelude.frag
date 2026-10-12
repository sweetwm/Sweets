#version 100
//_DEFINES_

#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif

precision highp float;
// an HDR scene is FP16, and a lowp default sampler would clip it
#if defined(EXTERNAL)
uniform highp samplerExternalOES tex;
#else
uniform highp sampler2D tex;
#endif

uniform float alpha;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

// draw area to window coordinates: scale in xy, offset in zw
uniform vec4 sweets_area_to_window;
// window coordinates to the window texture: scale in xy, offset in zw
uniform vec4 sweets_window_to_texture;

uniform float sweets_visibility;
uniform float sweets_direction;
uniform vec2 sweets_size;
uniform float sweets_scale;
uniform float sweets_seed;

// the window and its shadow; clear outside them
vec4 sweets_sample(vec2 coords) {
    vec2 texture_coords = coords * sweets_window_to_texture.xy + sweets_window_to_texture.zw;
    if (texture_coords.x < 0.0 || texture_coords.y < 0.0
            || texture_coords.x > 1.0 || texture_coords.y > 1.0) {
        return vec4(0.0);
    }
    vec4 color = texture2D(tex, texture_coords);
#if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0);
#endif
    return color;
}

// user code follows, so a GL error names the line in the user's own file
#line 1
