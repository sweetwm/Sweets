#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <wayland-server-core.h>
#include <wlr/backend/headless.h>
#include <wlr/backend/multi.h>
#include <wlr/interfaces/wlr_keyboard.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "diagnostics/crash.h"
#include "diagnostics/log.h"
#include "diagnostics/timing.h"
#include "input/input.h"

struct integration_server {
	struct sweets_compositor compositor;
	struct wlr_backend *headless_backend;
	struct wlr_keyboard keyboard;
	struct wlr_output *hotplug_output;
	struct wl_event_source *add_source;
	struct wl_event_source *remove_source;
	bool keyboard_initialized;
};

static const struct wlr_keyboard_impl keyboard_impl = {
	.name = "sweets-integration-keyboard",
};

static int handle_add_output(int signal, void *data) {
	(void)signal;
	struct integration_server *server = data;
	if (server->hotplug_output != NULL) {
		return 0;
	}
	server->hotplug_output =
		wlr_headless_add_output(server->headless_backend, 1024, 768);
	if (server->hotplug_output == NULL) {
		wlr_log(WLR_ERROR, "integration hotplug failed");
		wl_display_terminate(server->compositor.wl_display);
	} else {
		wlr_log(WLR_INFO, "integration hotplug added %s",
			server->hotplug_output->name);
	}
	return 0;
}

static void find_headless_backend(struct wlr_backend *backend, void *data) {
	struct integration_server *server = data;
	if (wlr_backend_is_headless(backend)) {
		server->headless_backend = backend;
	}
}

static bool find_backend(struct integration_server *server) {
	struct wlr_backend *backend = server->compositor.backend;
	if (wlr_backend_is_headless(backend)) {
		server->headless_backend = backend;
	} else if (wlr_backend_is_multi(backend)) {
		wlr_multi_for_each_backend(
			backend, find_headless_backend, server);
	}
	return server->headless_backend != NULL;
}

static bool add_keyboard(struct integration_server *server) {
	wlr_keyboard_init(
		&server->keyboard, &keyboard_impl, keyboard_impl.name);
	server->keyboard_initialized = true;
	wl_signal_emit_mutable(&server->headless_backend->events.new_input,
		&server->keyboard.base);
	return wlr_seat_get_keyboard(server->compositor.seat->wlr_seat) ==
	       &server->keyboard;
}

static int handle_remove_output(int signal, void *data) {
	(void)signal;
	struct integration_server *server = data;
	if (server->hotplug_output == NULL) {
		return 0;
	}
	struct wlr_output *output = server->hotplug_output;
	server->hotplug_output = NULL;
	wlr_log(WLR_INFO, "integration hotplug removing %s", output->name);
	wlr_output_destroy(output);
	return 0;
}

static bool install_hotplug_signals(struct integration_server *server) {
	struct wl_event_loop *loop = server->compositor.event_loop;
	server->add_source = wl_event_loop_add_signal(
		loop, SIGUSR1, handle_add_output, server);
	server->remove_source = wl_event_loop_add_signal(
		loop, SIGUSR2, handle_remove_output, server);
	return server->add_source != NULL && server->remove_source != NULL;
}

static void remove_hotplug_signals(struct integration_server *server) {
	if (server->add_source != NULL) {
		wl_event_source_remove(server->add_source);
	}
	if (server->remove_source != NULL) {
		wl_event_source_remove(server->remove_source);
	}
}

int main(int argc, char **argv) {
	if (argc != 2) {
		fprintf(stderr, "usage: %s LOG_PATH\n", argv[0]);
		return EXIT_FAILURE;
	}
	sweets_crash_handler_init();
	sweets_log_init(WLR_DEBUG, argv[1]);
	signal(SIGPIPE, SIG_IGN);

	struct integration_server server = {0};
	sweets_timer_start(&server.compositor.start_time);
	int exit_code = EXIT_FAILURE;
	if (!sweets_compositor_init(&server.compositor) ||
		!find_backend(&server) ||
		!sweets_compositor_start(&server.compositor) ||
		!add_keyboard(&server) || !install_hotplug_signals(&server)) {
		goto out;
	}
	sweets_compositor_run(&server.compositor);
	exit_code = EXIT_SUCCESS;

out:
	remove_hotplug_signals(&server);
	if (server.keyboard_initialized) {
		wlr_keyboard_finish(&server.keyboard);
	}
	sweets_compositor_finish(&server.compositor);
	wlr_log(WLR_INFO, "Sweets integration server exited");
	sweets_log_finish();
	return exit_code;
}
