#include <wayland-server-core.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "output/output.h"
#include "shell/navigation/direction.h"
#include "shell/navigation/focus.h"
#include "shell/view/view.h"
#include "workspace/special.h"
#include "workspace/workspace.h"

// Restore the last-focused window on the neighbor when it is a sensible
// directional landing, otherwise pick the geometric entry target
static struct sweets_view *cross_monitor_landing(
	struct sweets_compositor *compositor, struct sweets_output *from,
	int dx, int dy) {
	struct sweets_output *nout =
		sweets_output_in_direction(compositor, from, dx, dy);
	if (nout == NULL) {
		return NULL;
	}
	struct sweets_workspace *ws = &nout->workspaces[nout->active_workspace];

	struct sweets_view *land = sweets_view_workspace_exclusive(ws, NULL);
	if (land == NULL) {
		struct sweets_view *mru = sweets_view_workspace_mru(ws, NULL);
		if (mru != NULL && (mru->floating || sweets_is_frontier(mru, ws,
							     dx, dy))) {
			land = mru;
		} else {
			land = sweets_entry_target(ws, dx, dy);
			if (land == NULL) {
				land = mru; // workspace held only floating
					    // views
			}
		}
	}
	if (land == NULL) {
		return NULL;
	}
	sweets_output_activate(compositor, nout);
	sweets_view_focus(land);
	return land;
}

struct sweets_view *sweets_view_focus_direction(
	struct sweets_compositor *compositor, int dx, int dy) {
	if (sweets_special_workspace_visible(compositor)) {
		struct sweets_workspace *special =
			sweets_special_workspace(compositor);
		struct sweets_view *current = sweets_view_focused(compositor);
		if (current == NULL || current->workspace != special) {
			struct sweets_view *front =
				sweets_view_workspace_mru(special, NULL);
			if (front != NULL) {
				sweets_view_focus(front);
			}
			return front;
		}
		// A fullscreen/maximized window owns focus on its workspace
		if (current->mode != SWEETS_VIEW_NORMAL) {
			return NULL;
		}
		struct sweets_view *best = sweets_directional_neighbor(
			special, current, dx, dy, NULL);
		if (best != NULL) {
			sweets_view_focus(best);
		}
		return best;
	}

	struct sweets_output *output = sweets_output_current(compositor);
	if (output == NULL) {
		return NULL;
	}
	struct sweets_workspace *ws =
		&output->workspaces[output->active_workspace];
	struct sweets_view *current = sweets_view_focused(compositor);

	// No reference window: fall back to the front of this workspace
	if (current == NULL) {
		if (!wl_list_empty(&ws->views)) {
			struct sweets_view *front =
				wl_container_of(ws->views.next, front, link);
			sweets_view_focus(front);
			return front;
		}
		return NULL;
	}

	bool aligned = false;
	struct sweets_view *best = current->mode != SWEETS_VIEW_NORMAL
					   ? NULL
					   : sweets_directional_neighbor(ws,
						     current, dx, dy, &aligned);

	if (best != NULL && aligned) {
		sweets_view_focus(best);
		return best;
	}
	if (compositor->config->focus_cross_monitor) {
		struct sweets_view *crossed =
			cross_monitor_landing(compositor, output, dx, dy);
		if (crossed != NULL) {
			return crossed;
		}
	}
	if (best != NULL) {
		sweets_view_focus(best);
		return best;
	}
	return NULL;
}
