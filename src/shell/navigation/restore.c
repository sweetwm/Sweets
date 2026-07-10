#include "shell/navigation/restore.h"

#include <wayland-server-core.h>

#include "compositor/compositor.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/special.h"
#include "workspace/workspace.h"

static bool slot_member(
	struct sweets_workspace *ws, struct sweets_view *anchor) {
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		if (view == anchor) {
			return true;
		}
	}
	return false;
}

void sweets_view_slot_remember(struct sweets_view *view,
	struct sweets_workspace *source, struct sweets_workspace *heading) {
	if (heading != NULL && view->restore_ws == heading) {
		return;
	}
	view->restore_ws = source;
	struct wl_list *prev = view->link.prev;
	struct sweets_view *anchor = NULL;
	if (prev != &source->views) {
		anchor = wl_container_of(prev, anchor, link);
	}
	view->restore_prev = anchor;
}

void sweets_view_slot_insert(struct sweets_view *view,
	struct sweets_workspace *target, int dx, int dy) {
	if (target == NULL) {
		return;
	}
	struct wl_list *at = NULL;
	bool restored = false;
	if (view->restore_ws == target) {
		restored = true;
		if (view->restore_prev == NULL) {
			at = &target->views; // it was first: the master slot
		} else if (slot_member(target, view->restore_prev)) {
			at = &view->restore_prev->link; // its old neighbor
		} else {
			at = &target->views;
			struct sweets_view *first;
			wl_list_for_each (first, &target->views, link) {
				at = &first->link;
				break;
			}
		}
	}
	if (at == NULL) {
		at = (dx > 0 || dy > 0) ? &target->views : target->views.prev;
	}
	wl_list_insert(at, &view->link);
	if (restored) {
		view->restore_ws = NULL;
		view->restore_prev = NULL;
	}
}

static void forget_in(struct sweets_workspace *ws, struct sweets_view *gone) {
	struct sweets_view *view;
	wl_list_for_each (view, &ws->views, link) {
		if (view->restore_prev == gone) {
			view->restore_ws = NULL;
			view->restore_prev = NULL;
		}
	}
}

void sweets_view_slot_forget(
	struct sweets_compositor *compositor, struct sweets_view *gone) {
	gone->restore_ws = NULL;
	gone->restore_prev = NULL;
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
			forget_in(&output->workspaces[i], gone);
		}
	}
	struct sweets_workspace *special = sweets_special_workspace(compositor);
	if (special != NULL) {
		forget_in(special, gone);
	}
}
