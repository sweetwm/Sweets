#include "scene/color_management.h"

#include <stdlib.h>
#include <wlr/render/wlr_renderer.h>
#include <wlr/types/wlr_color_management_v1.h>
#include <wlr/types/wlr_color_representation_v1.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"

bool sweets_color_management_init(struct sweets_compositor *compositor) {
	if (!compositor->renderer->features.input_color_transform) {
		wlr_log(WLR_INFO, "color management unavailable: renderer "
				  "lacks input color "
				  "transform (needs the Vulkan renderer)");
		return true;
	}

	const enum wp_color_manager_v1_render_intent render_intents[] = {
		WP_COLOR_MANAGER_V1_RENDER_INTENT_PERCEPTUAL,
	};

	size_t transfer_functions_len = 0;
	enum wp_color_manager_v1_transfer_function *transfer_functions =
		wlr_color_manager_v1_transfer_function_list_from_renderer(
			compositor->renderer, &transfer_functions_len);
	size_t primaries_len = 0;
	enum wp_color_manager_v1_primaries *primaries =
		wlr_color_manager_v1_primaries_list_from_renderer(
			compositor->renderer, &primaries_len);

	struct wlr_color_manager_v1 *cm = wlr_color_manager_v1_create(
		compositor->wl_display, 2,
		&(struct wlr_color_manager_v1_options){
			.features =
				{
					.parametric = true,
					.set_mastering_display_primaries = true,
				},
			.render_intents = render_intents,
			.render_intents_len = sizeof(render_intents) /
					      sizeof(render_intents[0]),
			.transfer_functions = transfer_functions,
			.transfer_functions_len = transfer_functions_len,
			.primaries = primaries,
			.primaries_len = primaries_len,
		});

	free(transfer_functions);
	free(primaries);

	if (cm == NULL) {
		wlr_log(WLR_ERROR, "failed to create color-management manager");
		return false;
	}

	// The scene owns the manager and drives surface feedback + conversion
	wlr_scene_set_color_manager_v1(compositor->scene, cm);

	if (wlr_color_representation_manager_v1_create_with_renderer(
		    compositor->wl_display, 1, compositor->renderer) == NULL) {
		wlr_log(WLR_ERROR,
			"failed to create color-representation manager");
		return false;
	}

	wlr_log(WLR_INFO,
		"color management enabled (%zu transfer functions, "
		"%zu primaries)",
		transfer_functions_len, primaries_len);
	return true;
}
