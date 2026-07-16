#include "shell/view/surface_clip.h"

#include <wlr/types/wlr_scene.h>
#include <wlr/util/box.h>

#include "shell/view/view.h"

void sweets_view_clip_surface(struct sweets_view *view, int width, int height) {
	if (view == NULL || view->surface_tree == NULL) {
		return;
	}
	struct wlr_box geometry = sweets_view_geometry(view);
	struct wlr_box clip = {
		.x = geometry.x,
		.y = geometry.y,
		.width = width,
		.height = height,
	};
	wlr_scene_subsurface_tree_set_clip(&view->surface_tree->node, &clip);
}
