#ifndef SWEETS_LAYOUT_DROP_H
#define SWEETS_LAYOUT_DROP_H

struct sweets_view;

void sweets_layout_drop_view(struct sweets_view *view, double x, double y,
	double origin_x, double origin_y);

void sweets_layout_rehome_floating(
	struct sweets_view *view, double x, double y);

#endif
