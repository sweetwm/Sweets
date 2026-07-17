#include "compositor/scene_setup.h"

#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xdg_output_v1.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "compositor/scene_stack.h"
#include "output/gamma.h"
#include "output/management.h"
#include "scene/background.h"
#include "scene/color_management.h"

bool sweets_compositor_scene_init(struct sweets_compositor *compositor) {
	compositor->output_layout =
		wlr_output_layout_create(compositor->wl_display);
	if (compositor->output_layout == NULL) {
		wlr_log(WLR_ERROR, "failed to create output layout");
		return false;
	}
	if (wlr_xdg_output_manager_v1_create(compositor->wl_display,
		    compositor->output_layout) == NULL) {
		wlr_log(WLR_ERROR, "failed to create xdg-output manager");
		return false;
	}
	if (!sweets_output_management_init(compositor)) {
		return false;
	}

	compositor->scene = wlr_scene_create();
	if (compositor->scene == NULL) {
		wlr_log(WLR_ERROR, "failed to create scene");
		return false;
	}
	compositor->scene_layout = wlr_scene_attach_output_layout(
		compositor->scene, compositor->output_layout);
	if (compositor->scene_layout == NULL) {
		wlr_log(WLR_ERROR, "failed to attach scene output layout");
		return false;
	}
	if (!sweets_output_gamma_init(compositor) ||
		!sweets_color_management_init(compositor)) {
		return false;
	}
	if (!sweets_background_create(compositor)) {
		wlr_log(WLR_ERROR, "failed to create background");
		return false;
	}
	return sweets_scene_stack_init(compositor);
}
