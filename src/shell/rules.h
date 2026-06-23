#ifndef SWEETS_RULES_H
#define SWEETS_RULES_H

#include <stdbool.h>

#include "config/config.h"

struct sweets_view;
struct sweets_output;

struct sweets_view_rule_result {
	struct sweets_output *output;
	int workspace;
	bool has_workspace;
	bool has_floating;
	bool floating;
	bool has_focus;
	bool focus;
	bool has_size;
	double width, height; // > 1 pixels, 0 < v <= 1 fraction of the output
	bool has_anchor;
	enum sweets_window_anchor anchor;
	bool has_coords;
	double coords_x, coords_y;
	bool has_maximized;
	bool maximized;
	bool has_fullscreen;
	bool fullscreen;
};

struct sweets_view_rule_result sweets_view_rules_resolve(
	struct sweets_view *view);

#endif
