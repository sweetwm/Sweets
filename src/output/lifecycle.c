#include "output/output.h"

#include <stdlib.h>
#include <wayland-server-core.h>
#include <wlr/backend.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/log.h>

#include "anim/layout/cover.h"
#include "anim/view/mode_cover.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "input/seat/grab.h"
#include "layout/layout.h"
#include "output/configure.h"
#include "output/frame.h"
#include "output/management.h"
#include "output/transaction.h"
#include "scene/background.h"
#include "scene/tabbar.h"
#include "session/lock.h"
#include "shell/foreign_toplevel.h"
#include "shell/layer_shell.h"
#include "shell/view/view.h"
#include "workspace/ext_workspace.h"
#include "workspace/special.h"
#include "workspace/workspace.h"

struct output_build {
	struct sweets_compositor *compositor;
	struct wlr_output *wlr_output;
	struct sweets_output *output;
	struct wlr_output_layout_output *layout_output;
};

static void output_handle_request_state(
	struct wl_listener *listener, void *data) {
	struct sweets_output *output =
		wl_container_of(listener, output, request_state);
	const struct wlr_output_event_request_state *event = data;
	if (wlr_output_commit_state(output->wlr_output, event->state)) {
		sweets_output_management_publish(output->compositor);
	}
}

static void migrate_views(struct sweets_output *output) {
	struct sweets_compositor *compositor = output->compositor;
	struct sweets_output *target = NULL;
	struct sweets_output *candidate;
	wl_list_for_each (candidate, &compositor->outputs, link) {
		if (candidate != output) {
			target = candidate;
			break;
		}
	}

	for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
		struct sweets_view *view, *tmp;
		wl_list_for_each_safe (
			view, tmp, &output->workspaces[i].views, link) {
			wl_list_remove(&view->link);
			if (target != NULL) {
				struct sweets_workspace *dest =
					&target->workspaces[i];
				view->workspace = dest;
				wl_list_insert(&dest->views, &view->link);
				wlr_scene_node_set_enabled(
					&view->scene_tree->node,
					i == target->active_workspace);
			} else {
				view->workspace = NULL;
				wl_list_init(&view->link);
				wlr_scene_node_set_enabled(
					&view->scene_tree->node, false);
			}
			sweets_foreign_toplevel_update_outputs(view);
			sweets_foreign_toplevel_update_state(view);
		}
	}
}

static void output_unpublish(struct sweets_output *output) {
	struct sweets_compositor *compositor = output->compositor;
	wl_list_remove(&output->frame.link);
	wl_list_remove(&output->request_state.link);
	wl_list_remove(&output->destroy.link);
	wl_list_remove(&output->link);
	if (compositor->active_output == output) {
		compositor->active_output = NULL;
	}
	output->wlr_output->data = NULL;
}

static void output_handle_destroy(struct wl_listener *listener, void *data) {
	(void)data;
	struct sweets_output *output =
		wl_container_of(listener, output, destroy);
	struct sweets_compositor *compositor = output->compositor;
	for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
		sweets_layout_cover_finish(&output->workspaces[i]);
		sweets_mode_cover_finish(&output->workspaces[i], false);
	}

	if (!compositor->shutting_down) {
		sweets_resize_grab_abort(compositor);
		sweets_session_lock_remove_output(compositor, output);
		sweets_layer_close_output(output);
		sweets_ext_workspace_output_destroy(output);
	}

	output_unpublish(output);
	wlr_scene_output_destroy(output->scene_output);
	output->scene_output = NULL;
	wlr_output_layout_remove(compositor->output_layout, output->wlr_output);

	if (compositor->shutting_down) {
		free(output);
		return;
	}

	migrate_views(output);
	for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
		sweets_tabbar_destroy(&output->workspaces[i]);
	}
	sweets_special_workspace_output_destroyed(compositor, output);
	free(output);
	sweets_background_update(compositor);
	sweets_special_workspace_update(compositor);
	sweets_layout_arrange(compositor);
	sweets_output_management_publish(compositor);
}

static bool allocate_output(struct output_build *build) {
	struct sweets_output *output = calloc(1, sizeof(*output));
	if (output == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate output %s",
			build->wlr_output->name);
		return false;
	}
	output->compositor = build->compositor;
	output->wlr_output = build->wlr_output;
	output->master_percent = build->compositor->config->master_percent;
	for (int i = 0; i < SWEETS_DWINDLE_MAX_SPLITS; i++) {
		output->dwindle_ratio[i] = 50.0;
	}
	for (int i = 0; i < SWEETS_GRID_MAX_ROWS; i++) {
		output->grid_row_weight[i] = 1.0;
	}
	sweets_workspace_init(output);
	wl_list_init(&output->layer_surfaces);
	build->output = output;
	return true;
}

static bool output_build_create(
	void *data, enum sweets_output_transaction_step step) {
	struct output_build *build = data;
	switch (step) {
	case SWEETS_OUTPUT_STEP_ALLOCATE:
		return allocate_output(build);
	case SWEETS_OUTPUT_STEP_LAYOUT:
		build->layout_output = sweets_output_place(
			build->compositor, build->wlr_output);
		if (build->layout_output == NULL) {
			wlr_log(WLR_ERROR, "failed to place output %s",
				build->wlr_output->name);
		}
		return build->layout_output != NULL;
	case SWEETS_OUTPUT_STEP_SCENE:
		build->output->scene_output = wlr_scene_output_create(
			build->compositor->scene, build->wlr_output);
		if (build->output->scene_output == NULL) {
			wlr_log(WLR_ERROR,
				"failed to create scene output for %s",
				build->wlr_output->name);
			return false;
		}
		wlr_scene_output_layout_add_output(
			build->compositor->scene_layout, build->layout_output,
			build->output->scene_output);
		wlr_scene_output_set_position(build->output->scene_output,
			build->layout_output->x, build->layout_output->y);
		return true;
	case SWEETS_OUTPUT_STEP_SESSION_LOCK:
		return sweets_session_lock_add_output(
			build->compositor, build->output);
	case SWEETS_OUTPUT_STEP_WORKSPACES:
		return sweets_ext_workspace_output_create(build->output);
	case SWEETS_OUTPUT_STEP_CONFIGURE:
		if (!sweets_output_commit_configured_state(
			    build->compositor, build->wlr_output)) {
			return false;
		}
		sweets_session_lock_reconfigure_output(
			build->compositor, build->output);
		return true;
	case SWEETS_OUTPUT_STEP_COUNT:
		break;
	}
	return false;
}

static void output_build_destroy(
	void *data, enum sweets_output_transaction_step step) {
	struct output_build *build = data;
	switch (step) {
	case SWEETS_OUTPUT_STEP_ALLOCATE:
		free(build->output);
		build->output = NULL;
		break;
	case SWEETS_OUTPUT_STEP_LAYOUT:
		wlr_output_layout_remove(
			build->compositor->output_layout, build->wlr_output);
		build->layout_output = NULL;
		break;
	case SWEETS_OUTPUT_STEP_SCENE:
		wlr_scene_output_destroy(build->output->scene_output);
		build->output->scene_output = NULL;
		break;
	case SWEETS_OUTPUT_STEP_SESSION_LOCK:
		sweets_session_lock_remove_output(
			build->compositor, build->output);
		break;
	case SWEETS_OUTPUT_STEP_WORKSPACES:
		sweets_ext_workspace_output_destroy(build->output);
		break;
	case SWEETS_OUTPUT_STEP_CONFIGURE:
	case SWEETS_OUTPUT_STEP_COUNT:
		break;
	}
}

static void output_build_publish(void *data) {
	struct output_build *build = data;
	struct sweets_output *output = build->output;
	output->frame.notify = sweets_output_handle_frame;
	wl_signal_add(&build->wlr_output->events.frame, &output->frame);
	output->request_state.notify = output_handle_request_state;
	wl_signal_add(&build->wlr_output->events.request_state,
		&output->request_state);
	output->destroy.notify = output_handle_destroy;
	wl_signal_add(&build->wlr_output->events.destroy, &output->destroy);
	wl_list_insert(&build->compositor->outputs, &output->link);
	if (build->compositor->active_output == NULL) {
		build->compositor->active_output = output;
	}
	build->wlr_output->data = output;
}

static const struct sweets_output_transaction_ops output_build_ops = {
	.create = output_build_create,
	.destroy = output_build_destroy,
	.publish = output_build_publish,
};

static void server_handle_new_output(struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor =
		wl_container_of(listener, compositor, new_output);
	struct wlr_output *wlr_output = data;
	wlr_output->data = NULL;

	if (!wlr_output_init_render(
		    wlr_output, compositor->allocator, compositor->renderer)) {
		wlr_log(WLR_ERROR, "failed to init render for output %s",
			wlr_output->name);
		if (!sweets_output_disable_unmanaged(wlr_output)) {
			wl_display_terminate(compositor->wl_display);
		}
		return;
	}

	struct output_build build = {
		.compositor = compositor,
		.wlr_output = wlr_output,
	};
	if (!sweets_output_transaction_execute(&output_build_ops, &build)) {
		wlr_log(WLR_ERROR, "failed to construct output %s",
			wlr_output->name);
		if (!sweets_output_disable_unmanaged(wlr_output)) {
			wl_display_terminate(compositor->wl_display);
		}
		return;
	}

	sweets_layer_arrange(build.output);
	sweets_background_update(compositor);
	sweets_workspace_apply_config(compositor);
	wlr_log(WLR_INFO, "new output %s", wlr_output->name);
	sweets_output_management_publish(compositor);
}

void sweets_output_init(struct sweets_compositor *compositor) {
	wl_list_init(&compositor->outputs);
	compositor->new_output.notify = server_handle_new_output;
	wl_signal_add(&compositor->backend->events.new_output,
		&compositor->new_output);
}
