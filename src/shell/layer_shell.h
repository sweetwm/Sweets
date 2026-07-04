#ifndef SWEETS_LAYER_SHELL_H
#define SWEETS_LAYER_SHELL_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_output;
struct wlr_surface;

bool sweets_layer_shell_init(struct sweets_compositor *compositor);
void sweets_layer_shell_finish(struct sweets_compositor *compositor);
void sweets_layer_arrange(struct sweets_output *output);
void sweets_layer_close_output(struct sweets_output *output);
bool sweets_layer_surface_is_overlay(struct wlr_surface *surface);
// Give the keyboard to a clicked on-demand layer surface; no-op otherwise
void sweets_layer_focus_on_click(
	struct sweets_compositor *compositor, struct wlr_surface *surface);

#endif
