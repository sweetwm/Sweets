#include "sweets/output.h"

#include <stdlib.h>
#include <time.h>
#include <wlr/backend.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/log.h>

#include "sweets/server.h"

static void output_handle_frame(struct wl_listener *listener, void *data) {
	struct sweets_output *output = wl_container_of(listener, output, frame);
	struct wlr_scene_output *scene_output = output->scene_output;

	wlr_scene_output_commit(scene_output, NULL);

	struct timespec now;
	clock_gettime(CLOCK_MONOTONIC, &now);
	wlr_scene_output_send_frame_done(scene_output, &now);
}

static void output_handle_request_state(
	struct wl_listener *listener, void *data) {
	struct sweets_output *output =
		wl_container_of(listener, output, request_state);
	const struct wlr_output_event_request_state *event = data;
	wlr_output_commit_state(output->wlr_output, event->state);
}

static void output_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_output *output =
		wl_container_of(listener, output, destroy);

	// Remove listeners and the struct link from the server's output list
	wl_list_remove(&output->frame.link);
	wl_list_remove(&output->request_state.link);
	wl_list_remove(&output->destroy.link);
	wl_list_remove(&output->link);
	free(output);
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

	wlr_log(WLR_INFO, "new output %s", wlr_output->name);
}

void sweets_output_init(struct sweets_server *server) {
	wl_list_init(&server->outputs);
	server->new_output.notify = server_handle_new_output;
	wl_signal_add(&server->backend->events.new_output, &server->new_output);
}
