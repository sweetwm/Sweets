#ifndef SWEETS_LAYOUT_FLOATING_H
#define SWEETS_LAYOUT_FLOATING_H

#include <wlr/util/box.h>

struct sweets_view;
struct sweets_output;

void sweets_layout_center_floating_on(struct sweets_view *view,
	struct sweets_output *output, struct wlr_box anchor);

void sweets_layout_center_floating(
	struct sweets_view *view, struct sweets_output *output);

void sweets_layout_apply_floating_rule_size(
	struct sweets_view *view, double w, double h);

void sweets_view_toggle_floating(struct sweets_view *view);

#endif
