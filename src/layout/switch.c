#include "layout/layout.h"

#include "anim/layout_morph.h"
#include "anim/workspace_slide.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/trace.h"
#include "ipc/event.h"
#include "layout/registry.h"
#include "layout/transition.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/special.h"
#include "workspace/workspace.h"

struct sweets_workspace *sweets_layout_active_target(
	struct sweets_compositor *compositor) {
	struct sweets_view *focused = sweets_view_focused(compositor);
	if (focused != NULL && sweets_special_workspace_contains(focused)) {
		return focused->workspace;
	}
	struct sweets_output *output = sweets_output_current(compositor);
	return output != NULL ? sweets_output_active_workspace(output) : NULL;
}

static void apply_layout_kind(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace, enum sweets_layout_kind kind) {
	sweets_ws_slide_prepare_mutation(workspace->output);
	enum sweets_layout_kind from = workspace->layout;
	workspace->layout = kind;
	sweets_layout_morph_prepare(workspace, from, kind);
	sweets_layout_arrange(compositor);
	sweets_ipc_emit_layout(compositor, workspace);
}

static bool coordinate_layout_switch(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	const struct sweets_config *config = compositor->config;
	return !workspace->special && config->anim_enabled &&
	       config->anim_window_move_enabled &&
	       config->anim_window_move_ms > 0 &&
	       sweets_workspace_is_visible(workspace);
}

void sweets_layout_set_kind(
	struct sweets_compositor *compositor, enum sweets_layout_kind kind) {
	struct sweets_workspace *workspace =
		sweets_layout_active_target(compositor);
	if (workspace == NULL) {
		return;
	}
	enum sweets_layout_transition_decision decision =
		sweets_layout_transition_request(workspace, kind,
			coordinate_layout_switch(compositor, workspace));
	if (decision != SWEETS_LAYOUT_TRANSITION_APPLY) {
		if (decision == SWEETS_LAYOUT_TRANSITION_DEFER) {
			sweets_trace_reveal("layout defer ws=%d target=%s",
				workspace->index + 1,
				sweets_layout_kind_name(kind));
		}
		return;
	}
	apply_layout_kind(compositor, workspace, kind);
	sweets_layout_transition_poll(compositor, workspace);
}

void sweets_layout_transition_poll(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	enum sweets_layout_kind next;
	if (!sweets_layout_transition_take_settled(workspace, &next)) {
		return;
	}
	enum sweets_layout_transition_decision decision =
		sweets_layout_transition_request(workspace, next,
			coordinate_layout_switch(compositor, workspace));
	if (decision != SWEETS_LAYOUT_TRANSITION_APPLY) {
		return;
	}
	sweets_trace_reveal("layout dispatch ws=%d target=%s",
		workspace->index + 1, sweets_layout_kind_name(next));
	apply_layout_kind(compositor, workspace, next);
	sweets_layout_transition_poll(compositor, workspace);
}

void sweets_layout_cycle_kind(struct sweets_compositor *compositor, int dir) {
	struct sweets_workspace *workspace =
		sweets_layout_active_target(compositor);
	if (workspace == NULL) {
		return;
	}
	const struct sweets_config *config = compositor->config;
	const enum sweets_layout_kind *list = config->layout_cycle;
	size_t len = config->layout_cycle_len;
	if (list == NULL || len == 0) {
		len = sweets_layout_kinds_all(&list);
	}
	sweets_layout_set_kind(compositor,
		sweets_layout_kind_cycle_in(list, len,
			sweets_layout_transition_requested(workspace), dir));
}
