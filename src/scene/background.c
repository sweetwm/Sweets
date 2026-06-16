#include "scene/background.h"

#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>

#include "compositor.h"
#include "config/config.h"

bool sweets_background_create(struct sweets_compositor *compositor) {
	// Lowest node in the scene so wallpaper/layer clients sit on top
	compositor->background_rect = wlr_scene_rect_create(
		&compositor->scene->tree, 0, 0, compositor->config->background);
	return compositor->background_rect != NULL;
}

void sweets_background_update(struct sweets_compositor *compositor) {
	if (compositor->background_rect == NULL) {
		return;
	}
	struct wlr_box box;
	wlr_output_layout_get_box(compositor->output_layout, NULL, &box);
	wlr_scene_node_set_position(
		&compositor->background_rect->node, box.x, box.y);
	wlr_scene_rect_set_size(
		compositor->background_rect, box.width, box.height);
	wlr_scene_rect_set_color(
		compositor->background_rect, compositor->config->background);
}
