#include "sweets/output.h"

#include <stdlib.h>
#include <time.h>
#include <wlr/backend.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/log.h>

#include "sweets/layer_shell.h"
#include "sweets/layout.h"
#include "sweets/log.h"
#include "sweets/server.h"
#include "sweets/timing.h"
#include "sweets/view.h"
#include "sweets/workspace.h"

static void output_handle_frame(struct wl_listener *listener, void *data) {
	struct sweets_output *output = wl_container_of(listener, output, frame);
	struct wlr_scene_output *scene_output = output->scene_output;

	wlr_scene_output_commit(scene_output, NULL);

	struct timespec now;
	clock_gettime(CLOCK_MONOTONIC, &now);
	wlr_scene_output_send_frame_done(scene_output, &now);

	// Startup "time to first frame": the practical open-speed metric
	if (!output->server->first_frame_logged) {
		output->server->first_frame_logged = true;
		wlr_log(WLR_INFO, "first frame in %.1f ms",
			sweets_timer_elapsed_ms(&output->server->start_time));
	}
}

static void output_handle_request_state(
	struct wl_listener *listener, void *data) {
	struct sweets_output *output =
		wl_container_of(listener, output, request_state);
	const struct wlr_output_event_request_state *event = data;
	wlr_output_commit_state(output->wlr_output, event->state);
}

// Re-home this output's views onto another output, or detach them when this is
// the last output, so freeing the output never leaves dangling view links
static void migrate_views(struct sweets_output *output) {
	struct sweets_server *server = output->server;
	struct sweets_output *target = NULL;
	struct sweets_output *candidate;
	wl_list_for_each (candidate, &server->outputs, link) {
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
		}
	}
}

static void output_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_output *output =
		wl_container_of(listener, output, destroy);
	struct sweets_server *server = output->server;

	// Close layer surfaces while the output is still valid (their handlers
	// unlink and free themselves)
	sweets_layer_close_output(output);

	wl_list_remove(&output->frame.link);
	wl_list_remove(&output->request_state.link);
	wl_list_remove(&output->destroy.link);
	wl_list_remove(&output->link);

	// Re-home views only after this output left the list, so the
	// destination search and re-tile see the surviving outputs
	migrate_views(output);
	free(output);
	sweets_layout_arrange(server);
}

static void server_handle_new_output(struct wl_listener *listener, void *data) {
	struct sweets_server *server =
		wl_container_of(listener, server, new_output);
	struct wlr_output *wlr_output = data;

	// Bind the output to our renderer/allocator so it can be committed
	if (!wlr_output_init_render(
		    wlr_output, server->allocator, server->renderer)) {
		wlr_log(WLR_ERROR, "failed to init render for output %s",
			wlr_output->name);
		return;
	}

	// Enable the output and apply its preferred mode where one exists
	struct wlr_output_state state;
	wlr_output_state_init(&state);
	wlr_output_state_set_enabled(&state, true);
	struct wlr_output_mode *mode = wlr_output_preferred_mode(wlr_output);
	if (mode != NULL) {
		wlr_output_state_set_mode(&state, mode);
	} else {
		// No modes (e.g. some virtual outputs): commit enabled-only and
		// hope the backend picks something sane
		sweets_log_warn(
			"output %s has no preferred mode", wlr_output->name);
	}
	bool committed = wlr_output_commit_state(wlr_output, &state);
	wlr_output_state_finish(&state);
	if (!committed) {
		wlr_log(WLR_ERROR, "failed to commit state for output %s",
			wlr_output->name);
		return;
	}

	struct sweets_output *output = calloc(1, sizeof(*output));
	if (output == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate output %s",
			wlr_output->name);
		return;
	}
	output->server = server;
	output->wlr_output = wlr_output;
	sweets_workspace_init(output);
	wl_list_init(&output->layer_surfaces);

	output->frame.notify = output_handle_frame;
	wl_signal_add(&wlr_output->events.frame, &output->frame);
	output->request_state.notify = output_handle_request_state;
	wl_signal_add(
		&wlr_output->events.request_state, &output->request_state);
	output->destroy.notify = output_handle_destroy;
	wl_signal_add(&wlr_output->events.destroy, &output->destroy);

	wl_list_insert(&server->outputs, &output->link);

	// Position the output in the layout and bind it to a scene output so
	// the scene graph drives its frames
	struct wlr_output_layout_output *layout_output =
		wlr_output_layout_add_auto(server->output_layout, wlr_output);
	output->scene_output =
		wlr_scene_output_create(server->scene, wlr_output);
	if (layout_output != NULL && output->scene_output != NULL) {
		wlr_scene_output_layout_add_output(server->scene_layout,
			layout_output, output->scene_output);
	}

	// Seed usable_area to the full box now that the output is in the
	// layout
	sweets_layer_arrange(output);

	wlr_log(WLR_INFO, "new output %s", wlr_output->name);
}

void sweets_output_init(struct sweets_server *server) {
	wl_list_init(&server->outputs);
	server->new_output.notify = server_handle_new_output;
	wl_signal_add(&server->backend->events.new_output, &server->new_output);
}
