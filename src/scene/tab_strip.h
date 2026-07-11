#ifndef SWEETS_SCENE_TAB_STRIP_H
#define SWEETS_SCENE_TAB_STRIP_H

#include <wlr/util/box.h>

struct sweets_config;
struct sweets_view;
struct wlr_scene_tree;

void sweets_tab_strip_draw(struct wlr_scene_tree *tree, struct wlr_box bar,
	struct sweets_view **views, int count, struct sweets_view *active,
	const struct sweets_config *config, double scale);

void sweets_tab_strip_clip(struct wlr_scene_tree *tree, struct wlr_box bar,
	int count, const struct sweets_config *config, int origin_x,
	int origin_y, struct wlr_box ob);

#endif
