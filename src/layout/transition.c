#include "layout/transition.h"

#include <wayland-server-core.h>

#include "layout/visibility/occlusion.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

void sweets_layout_transition_init(struct sweets_workspace *workspace) {
	if (workspace == NULL) {
		return;
	}
	workspace->layout_transition = (struct sweets_layout_transition){0};
}

static bool transition_busy(struct sweets_workspace *workspace) {
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		bool hidden_monocle_sync =
			workspace->layout == SWEETS_LAYOUT_MONOCLE &&
			sweets_layout_view_target_occluded(view);
		if (view->txn_member ||
			((view->txn_late_reveal || view->pending_dirty) &&
				!hidden_monocle_sync) ||
			view->move_anim_active ||
			(view->open_anim_active &&
				view->open_anim_layout_reveal)) {
			return true;
		}
	}
	return false;
}

enum sweets_layout_transition_decision sweets_layout_transition_request(
	struct sweets_workspace *workspace, enum sweets_layout_kind kind,
	bool coordinate) {
	if (workspace == NULL) {
		return SWEETS_LAYOUT_TRANSITION_IGNORE;
	}
	struct sweets_layout_transition *transition =
		&workspace->layout_transition;
	if (!coordinate) {
		sweets_layout_transition_cancel(workspace);
		return workspace->layout == kind
			       ? SWEETS_LAYOUT_TRANSITION_IGNORE
			       : SWEETS_LAYOUT_TRANSITION_APPLY;
	}
	if (transition->active) {
		if (kind == transition->to) {
			transition->pending = false;
			return SWEETS_LAYOUT_TRANSITION_DEFER;
		}
		if (transition->pending && transition->pending_kind == kind) {
			return SWEETS_LAYOUT_TRANSITION_IGNORE;
		}
		transition->pending = true;
		transition->pending_kind = kind;
		return SWEETS_LAYOUT_TRANSITION_DEFER;
	}
	if (workspace->layout == kind) {
		return SWEETS_LAYOUT_TRANSITION_IGNORE;
	}
	transition->active = true;
	transition->pending = false;
	transition->from = workspace->layout;
	transition->to = kind;
	return SWEETS_LAYOUT_TRANSITION_APPLY;
}

enum sweets_layout_kind sweets_layout_transition_requested(
	const struct sweets_workspace *workspace) {
	if (workspace == NULL) {
		return SWEETS_LAYOUT_TILE;
	}
	const struct sweets_layout_transition *transition =
		&workspace->layout_transition;
	return transition->active && transition->pending
		       ? transition->pending_kind
		       : workspace->layout;
}

bool sweets_layout_transition_take_settled(
	struct sweets_workspace *workspace, enum sweets_layout_kind *next) {
	if (workspace == NULL || next == NULL ||
		!workspace->layout_transition.active ||
		transition_busy(workspace)) {
		return false;
	}
	struct sweets_layout_transition *transition =
		&workspace->layout_transition;
	transition->active = false;
	if (!transition->pending) {
		return false;
	}
	*next = transition->pending_kind;
	transition->pending = false;
	return *next != workspace->layout;
}

void sweets_layout_transition_cancel(struct sweets_workspace *workspace) {
	if (workspace == NULL) {
		return;
	}
	workspace->layout_transition.active = false;
	workspace->layout_transition.pending = false;
}
