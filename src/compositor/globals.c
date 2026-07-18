#include "compositor/globals.h"

#include <wlr/backend.h>
#include <wlr/render/wlr_renderer.h>
#include <wlr/types/wlr_alpha_modifier_v1.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_content_type_v1.h>
#include <wlr/types/wlr_data_device.h>
#include <wlr/types/wlr_fractional_scale_v1.h>
#include <wlr/types/wlr_linux_drm_syncobj_v1.h>
#include <wlr/types/wlr_presentation_time.h>
#include <wlr/types/wlr_single_pixel_buffer_v1.h>
#include <wlr/types/wlr_subcompositor.h>
#include <wlr/types/wlr_tablet_v2.h>
#include <wlr/types/wlr_viewporter.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "input/protocols/selection.h"
#include "output/tearing.h"

#define SWEETS_WLR_COMPOSITOR_VERSION 6

bool sweets_compositor_globals_init(struct sweets_compositor *compositor) {
	compositor->wlr_compositor =
		wlr_compositor_create(compositor->wl_display,
			SWEETS_WLR_COMPOSITOR_VERSION, compositor->renderer);
	if (compositor->wlr_compositor == NULL) {
		wlr_log(WLR_ERROR, "failed to create compositor global");
		return false;
	}
	compositor->subcompositor =
		wlr_subcompositor_create(compositor->wl_display);
	if (compositor->subcompositor == NULL) {
		wlr_log(WLR_ERROR, "failed to create subcompositor global");
		return false;
	}
	compositor->data_device_manager =
		wlr_data_device_manager_create(compositor->wl_display);
	if (compositor->data_device_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create data-device manager");
		return false;
	}
	if (!sweets_selection_init(compositor)) {
		return false;
	}
	compositor->tablet_manager =
		wlr_tablet_v2_create(compositor->wl_display);
	if (compositor->tablet_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create tablet-v2 manager");
		return false;
	}
	if (wlr_viewporter_create(compositor->wl_display) == NULL) {
		wlr_log(WLR_ERROR, "failed to create viewporter global");
		return false;
	}
	if (wlr_fractional_scale_manager_v1_create(compositor->wl_display, 1) ==
		NULL) {
		wlr_log(WLR_ERROR, "failed to create fractional-scale manager");
		return false;
	}
	if (wlr_single_pixel_buffer_manager_v1_create(compositor->wl_display) ==
		NULL) {
		wlr_log(WLR_ERROR,
			"failed to create single-pixel-buffer manager");
		return false;
	}
	if (wlr_alpha_modifier_v1_create(compositor->wl_display) == NULL) {
		wlr_log(WLR_ERROR, "failed to create alpha-modifier manager");
		return false;
	}
	if (wlr_presentation_create(
		    compositor->wl_display, compositor->backend, 2) == NULL) {
		wlr_log(WLR_ERROR,
			"failed to create presentation-time manager");
		return false;
	}
	if (!sweets_tearing_init(compositor)) {
		return false;
	}
	compositor->content_type_manager =
		wlr_content_type_manager_v1_create(compositor->wl_display, 1);
	if (compositor->content_type_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create content-type manager");
		return false;
	}

	int drm_fd = wlr_renderer_get_drm_fd(compositor->renderer);
	if (compositor->config->explicit_sync && drm_fd >= 0 &&
		compositor->renderer->features.timeline &&
		compositor->backend->features.timeline) {
		if (wlr_linux_drm_syncobj_manager_v1_create(
			    compositor->wl_display, 1, drm_fd) == NULL) {
			wlr_log(WLR_ERROR, "explicit sync unavailable: manager "
					   "creation failed");
		}
	} else if (!compositor->config->explicit_sync) {
		wlr_log(WLR_INFO, "explicit sync disabled by config");
	} else {
		wlr_log(WLR_INFO, "explicit sync unavailable: renderer or "
				  "backend lacks support");
	}
	return true;
}
