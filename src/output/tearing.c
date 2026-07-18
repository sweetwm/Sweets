#include "output/tearing.h"
#include "output/protocols.h"

#include <wlr/types/wlr_content_type_v1.h>
#include <wlr/types/wlr_tearing_control_v1.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

bool sweets_tearing_init(struct sweets_compositor *compositor) {
	compositor->tearing_manager = wlr_tearing_control_manager_v1_create(
		compositor->wl_display, 1);
	if (compositor->tearing_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create tearing-control manager");
		return false;
	}
	return true;
}

static struct sweets_view *fullscreen_view(struct sweets_output *output) {
	struct sweets_workspace *workspace =
		&output->workspaces[output->active_workspace];
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (view->mode == SWEETS_VIEW_FULLSCREEN) {
			return view;
		}
	}
	return NULL;
}

bool sweets_output_wants_tearing(struct sweets_output *output) {
	struct sweets_compositor *compositor = output->compositor;
	if (compositor->tearing_manager == NULL || compositor->config == NULL ||
		!compositor->config->allow_tearing) {
		return false;
	}
	struct sweets_view *view = fullscreen_view(output);
	if (view == NULL || view->surface == NULL) {
		return false;
	}
	if (wlr_tearing_control_manager_v1_surface_hint_from_surface(
		    compositor->tearing_manager, view->surface) ==
		WP_TEARING_CONTROL_V1_PRESENTATION_HINT_ASYNC) {
		return true;
	}
	return compositor->content_type_manager != NULL &&
	       wlr_surface_get_content_type_v1(compositor->content_type_manager,
		       view->surface) == WP_CONTENT_TYPE_V1_TYPE_GAME;
}
