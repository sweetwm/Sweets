#include "output/protocols.h"

#include <wlr/types/wlr_gamma_control_v1.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"

bool sweets_output_gamma_init(struct sweets_compositor *compositor) {
	compositor->gamma_control_manager =
		wlr_gamma_control_manager_v1_create(compositor->wl_display);
	if (compositor->gamma_control_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create gamma-control manager");
		return false;
	}

	wlr_scene_set_gamma_control_manager_v1(
		compositor->scene, compositor->gamma_control_manager);
	return true;
}

void sweets_output_gamma_finish(struct sweets_compositor *compositor) {
	compositor->gamma_control_manager = NULL;
}
