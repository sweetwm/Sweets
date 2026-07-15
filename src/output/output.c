#include "output/output.h"

#include <limits.h>
#include <stdlib.h>
#include <time.h>
#include <wlr/backend.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/log.h>

#include "anim/layout/cover.h"
#include "anim/output_mask.h"
#include "anim/view/mode_cover.h"
#include "anim/view/move.h"
#include "anim/view/open.h"
#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/log.h"
#include "diagnostics/output_commit.h"
#include "diagnostics/timing.h"
#include "diagnostics/trace.h"
#include "input/seat/grab.h"
#include "layout/layout.h"
#include "output/management.h"
#include "output/tearing.h"
#include "scene/background.h"
#include "scene/tabbar.h"
#include "session/lock.h"
#include "shell/foreign_toplevel.h"
#include "shell/layer_shell.h"
#include "shell/view/close.h"
#include "shell/view/view.h"
#include "workspace/ext_workspace.h"
#include "workspace/special.h"
#include "workspace/workspace.h"

static const struct sweets_monitor_config *monitor_config_for(
	struct sweets_compositor *compositor, struct wlr_output *wlr_output) {
	return sweets_config_find_monitor(compositor->config, wlr_output->name);
}

static struct wlr_output_mode *select_configured_mode(
	struct wlr_output *wlr_output,
	const struct sweets_monitor_config *monitor) {
	struct wlr_output_mode *mode;
	struct wlr_output_mode *best = NULL;
	int best_diff = INT_MAX;
	wl_list_for_each (mode, &wlr_output->modes, link) {
		if (mode->width != monitor->width ||
			mode->height != monitor->height) {
			continue;
		}
		if (monitor->refresh_mhz == 0) {
			if (best == NULL || mode->refresh > best->refresh) {
				best = mode;
			}
			continue;
		}
		int diff = abs(mode->refresh - monitor->refresh_mhz);
		if (diff < best_diff) {
			best_diff = diff;
			best = mode;
		}
	}
	return best;
}

static void set_configured_mode(struct wlr_output_state *state,
	struct wlr_output *wlr_output,
	const struct sweets_monitor_config *monitor) {
	if (monitor != NULL && monitor->has_mode) {
		if (wl_list_empty(&wlr_output->modes)) {
			wlr_output_state_set_custom_mode(state, monitor->width,
				monitor->height, monitor->refresh_mhz);
			return;
		}
		struct wlr_output_mode *mode =
			select_configured_mode(wlr_output, monitor);
		if (mode != NULL) {
			wlr_output_state_set_mode(state, mode);
			return;
		}
		wlr_log(WLR_ERROR,
			"configured mode %dx%d@%.3fHz unavailable for %s; "
			"using preferred mode",
			monitor->width, monitor->height,
			monitor->refresh_mhz / 1000.0, wlr_output->name);
	}

	struct wlr_output_mode *mode = wlr_output_preferred_mode(wlr_output);
	if (mode != NULL) {
		wlr_output_state_set_mode(state, mode);
	} else {
		sweets_log_warn(
			"output %s has no preferred mode", wlr_output->name);
	}
}

static void build_output_state(struct wlr_output_state *state,
	struct wlr_output *wlr_output,
	const struct sweets_monitor_config *monitor, bool allow_adaptive_sync) {
	bool enable =
		monitor == NULL || !monitor->has_enabled || monitor->enabled;
	wlr_output_state_set_enabled(state, enable);
	if (!enable) {
		return;
	}
	set_configured_mode(state, wlr_output, monitor);
	if (monitor != NULL && monitor->has_scale) {
		wlr_output_state_set_scale(state, monitor->scale);
	}
	if (monitor != NULL && monitor->has_transform) {
		wlr_output_state_set_transform(state, monitor->transform);
	}
	if (allow_adaptive_sync && monitor != NULL &&
		monitor->has_adaptive_sync &&
		wlr_output->adaptive_sync_supported) {
		wlr_output_state_set_adaptive_sync_enabled(
			state, monitor->adaptive_sync);
	}
}

static bool commit_configured_state(
	struct sweets_compositor *compositor, struct wlr_output *wlr_output) {
	const struct sweets_monitor_config *monitor =
		monitor_config_for(compositor, wlr_output);

	bool want_adaptive_sync = monitor != NULL &&
				  monitor->has_adaptive_sync &&
				  monitor->adaptive_sync;
	if (want_adaptive_sync && !wlr_output->adaptive_sync_supported) {
		sweets_log_warn("output %s does not support adaptive sync",
			wlr_output->name);
	}

	struct wlr_output_state state;
	wlr_output_state_init(&state);
	build_output_state(&state, wlr_output, monitor, true);
	bool committed = wlr_output_commit_state(wlr_output, &state);
	wlr_output_state_finish(&state);

	if (!committed && monitor != NULL && monitor->has_adaptive_sync &&
		wlr_output->adaptive_sync_supported) {
		sweets_log_warn(
			"output %s rejected adaptive sync; retrying without",
			wlr_output->name);
		wlr_output_state_init(&state);
		build_output_state(&state, wlr_output, monitor, false);
		committed = wlr_output_commit_state(wlr_output, &state);
		wlr_output_state_finish(&state);
	}
	if (!committed) {
		wlr_log(WLR_ERROR, "failed to commit state for output %s",
			wlr_output->name);
		return false;
	}
	return true;
}

static struct wlr_output_layout_output *place_output(
	struct sweets_compositor *compositor, struct wlr_output *wlr_output) {
	const struct sweets_monitor_config *monitor =
		monitor_config_for(compositor, wlr_output);
	if (monitor != NULL && monitor->has_position) {
		return wlr_output_layout_add(compositor->output_layout,
			wlr_output, monitor->x, monitor->y);
	}
	return wlr_output_layout_add_auto(
		compositor->output_layout, wlr_output);
}

static void log_commit_report(struct sweets_output *output,
	const struct sweets_output_commit_report *report) {
	double duration_ms = (double)report->duration_us / 1000.0;
	if (report->recovered) {
		sweets_log_warn(
			"output %s scene commit recovered after %llu failures "
			"across %llu frames in %.3f ms",
			output->wlr_output->name,
			(unsigned long long)report->failure_count,
			(unsigned long long)report->frame_count, duration_ms);
		return;
	}

	sweets_log_warn("output %s scene commits: %llu failures across %llu "
			"frames in %.3f ms",
		output->wlr_output->name,
		(unsigned long long)report->failure_count,
		(unsigned long long)report->frame_count, duration_ms);
}

static bool commit_output_frame(struct sweets_output *output) {
	struct wlr_scene_output *scene_output = output->scene_output;
	if (sweets_output_wants_tearing(output)) {
		struct wlr_output_state state;
		wlr_output_state_init(&state);
		if (wlr_scene_output_build_state(scene_output, &state, NULL)) {
			state.tearing_page_flip = true;
			if (!wlr_output_test_state(
				    output->wlr_output, &state)) {
				state.tearing_page_flip = false;
			}
			bool committed = wlr_output_commit_state(
				output->wlr_output, &state);
			wlr_output_state_finish(&state);
			return committed;
		}
		wlr_output_state_finish(&state);
	}
	return wlr_scene_output_commit(scene_output, NULL);
}

static void output_handle_frame(struct wl_listener *listener, void *data) {
	struct sweets_output *output = wl_container_of(listener, output, frame);
	struct wlr_scene_output *scene_output = output->scene_output;

	// advance the workspace-switch slide, then keep the frames coming while
	// it runs (vsync-paced, no timer)
	if (sweets_ws_slide_tick(output)) {
		wlr_output_schedule_frame(output->wlr_output);
	}
	// tiled move/resize animations, also per-view and vsync-paced
	if (sweets_anim_move_tick(output)) {
		wlr_output_schedule_frame(output->wlr_output);
	}
	sweets_close_snapshots_tick(output);
	// open reveals follow the freshly-advanced tiled movement edge
	if (sweets_anim_open_tick(output)) {
		wlr_output_schedule_frame(output->wlr_output);
	}
	sweets_layout_transition_poll(
		output->compositor, sweets_output_active_workspace(output));

	struct timespec now;
	sweets_anim_output_mask_begin(output);
	bool committed = commit_output_frame(output);
	sweets_anim_output_mask_end(output);
	clock_gettime(CLOCK_MONOTONIC, &now);
	struct sweets_output_commit_report report;
	if (sweets_output_commit_record(
		    &output->commit_diagnostics, committed, &now, &report)) {
		log_commit_report(output, &report);
	}
	wlr_scene_output_send_frame_done(scene_output, &now);
	sweets_trace_reveal("output=%s frame-done", output->wlr_output->name);

	// Startup time-to-first-frame
	if (!output->compositor->first_frame_logged) {
		output->compositor->first_frame_logged = true;
		wlr_log(WLR_INFO, "first frame in %.1f ms",
			sweets_timer_elapsed_ms(
				&output->compositor->start_time));
	}
}

static void output_handle_request_state(
	struct wl_listener *listener, void *data) {
	struct sweets_output *output =
		wl_container_of(listener, output, request_state);
	const struct wlr_output_event_request_state *event = data;
	if (wlr_output_commit_state(output->wlr_output, event->state)) {
		sweets_output_management_publish(output->compositor);
	}
}

// Move this output's views to another output, or detach them if it was the last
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
				sweets_foreign_toplevel_update_outputs(view);
				sweets_foreign_toplevel_update_state(view);
			} else {
				view->workspace = NULL;
				wl_list_init(&view->link);
				wlr_scene_node_set_enabled(
					&view->scene_tree->node, false);
				sweets_foreign_toplevel_update_outputs(view);
				sweets_foreign_toplevel_update_state(view);
			}
		}
	}
}

static void output_handle_destroy(struct wl_listener *listener, void *data) {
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

		// Close layer surfaces while the output is still valid
		sweets_layer_close_output(output);
		sweets_ext_workspace_output_destroy(output);
	}

	wl_list_remove(&output->frame.link);
	wl_list_remove(&output->request_state.link);
	wl_list_remove(&output->destroy.link);
	wl_list_remove(&output->link);
	if (compositor->active_output == output) {
		compositor->active_output = NULL;
	}
	output->wlr_output->data = NULL;

	if (compositor->shutting_down) {
		free(output);
		return;
	}

	// Re-home views only after this output left the list
	migrate_views(output);
	// Drop tab strips still parented to the shared scene tree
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

static void server_handle_new_output(struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor =
		wl_container_of(listener, compositor, new_output);
	struct wlr_output *wlr_output = data;

	// Bind to our renderer/allocator so the output can be committed
	if (!wlr_output_init_render(
		    wlr_output, compositor->allocator, compositor->renderer)) {
		wlr_log(WLR_ERROR, "failed to init render for output %s",
			wlr_output->name);
		return;
	}

	if (!commit_configured_state(compositor, wlr_output)) {
		return;
	}

	struct sweets_output *output = calloc(1, sizeof(*output));
	if (output == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate output %s",
			wlr_output->name);
		return;
	}
	output->compositor = compositor;
	output->wlr_output = wlr_output;
	wlr_output->data = output;
	output->master_percent = compositor->config->master_percent;
	for (int s = 0; s < SWEETS_DWINDLE_MAX_SPLITS; s++) {
		output->dwindle_ratio[s] = 50.0; // even splits until resized
	}
	for (int r = 0; r < SWEETS_GRID_MAX_ROWS; r++) {
		output->grid_row_weight[r] = 1.0; // even rows until resized
	}
	sweets_workspace_init(output);
	wl_list_init(&output->layer_surfaces);
	if (!sweets_ext_workspace_output_create(output)) {
		wlr_output->data = NULL;
		free(output);
		wl_display_terminate(compositor->wl_display);
		return;
	}

	output->frame.notify = output_handle_frame;
	wl_signal_add(&wlr_output->events.frame, &output->frame);
	output->request_state.notify = output_handle_request_state;
	wl_signal_add(
		&wlr_output->events.request_state, &output->request_state);
	output->destroy.notify = output_handle_destroy;
	wl_signal_add(&wlr_output->events.destroy, &output->destroy);

	wl_list_insert(&compositor->outputs, &output->link);
	if (compositor->active_output == NULL) {
		compositor->active_output = output;
	}

	// Add to the layout and bind a scene output so the scene drives frames
	struct wlr_output_layout_output *layout_output =
		place_output(compositor, wlr_output);
	output->scene_output =
		wlr_scene_output_create(compositor->scene, wlr_output);
	if (layout_output != NULL && output->scene_output != NULL) {
		wlr_scene_output_layout_add_output(compositor->scene_layout,
			layout_output, output->scene_output);
	}

	// Seed usable_area to the full box
	sweets_layer_arrange(output);
	sweets_background_update(compositor);
	sweets_workspace_apply_config(compositor);
	if (!sweets_session_lock_add_output(compositor, output)) {
		wl_display_terminate(compositor->wl_display);
		return;
	}

	wlr_log(WLR_INFO, "new output %s", wlr_output->name);
	sweets_output_management_publish(compositor);
}

void sweets_output_init(struct sweets_compositor *compositor) {
	wl_list_init(&compositor->outputs);
	compositor->new_output.notify = server_handle_new_output;
	wl_signal_add(&compositor->backend->events.new_output,
		&compositor->new_output);
}

void sweets_output_refresh_layout(struct sweets_compositor *compositor) {
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		sweets_session_lock_reconfigure_output(compositor, output);
		sweets_layer_arrange(output);
	}
	sweets_background_update(compositor);
	sweets_special_workspace_update(compositor);
	sweets_layout_arrange(compositor);
}

void sweets_output_apply_config(struct sweets_compositor *compositor) {
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		commit_configured_state(compositor, output->wlr_output);
		place_output(compositor, output->wlr_output);
	}
	sweets_output_refresh_layout(compositor);
	sweets_output_management_publish(compositor);
}

bool sweets_output_reconfigure(
	struct sweets_compositor *compositor, struct sweets_output *output) {
	bool committed =
		commit_configured_state(compositor, output->wlr_output);
	place_output(compositor, output->wlr_output);
	sweets_output_refresh_layout(compositor);
	sweets_output_management_publish(compositor);
	return committed;
}

struct sweets_output *sweets_output_from_wlr(
	struct sweets_compositor *compositor, struct wlr_output *wlr_output) {
	if (wlr_output == NULL) {
		return NULL;
	}
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (output->wlr_output == wlr_output) {
			return output;
		}
	}
	return NULL;
}

void sweets_output_schedule_frame(struct sweets_output *output) {
	if (output == NULL || output->wlr_output == NULL) {
		return;
	}
	wlr_output_schedule_frame(output->wlr_output);
}

bool sweets_output_set_enabled(struct sweets_compositor *compositor,
	struct sweets_output *output, bool enabled) {
	struct sweets_monitor_config *monitor = sweets_config_monitor_mut(
		compositor->config, output->wlr_output->name);
	if (monitor == NULL) {
		return false;
	}
	sweets_monitor_config_set_enabled(monitor, enabled);
	return sweets_output_reconfigure(compositor, output);
}
