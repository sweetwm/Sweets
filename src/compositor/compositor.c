#include "compositor/compositor.h"

#include <signal.h>
#include <stdlib.h>
#include <wlr/backend.h>
#include <wlr/render/allocator.h>
#include <wlr/render/wlr_renderer.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/log.h>

#include "capture/capture.h"
#include "compositor/setup.h"
#include "config/config.h"
#include "config/environment.h"
#include "config/reload.h"
#include "diagnostics/timing.h"
#include "input/input.h"
#include "input/protocols/globals.h"
#include "input/protocols/ime.h"
#include "input/protocols/pointer_constraints.h"
#include "input/protocols/shortcuts_inhibit.h"
#include "ipc/ipc.h"
#include "notify/config_error.h"
#include "output/management.h"
#include "output/output.h"
#include "output/protocols.h"
#include "process/supervisor.h"
#include "scene/border.h"
#include "session/idle.h"
#include "session/lock.h"
#include "session/session.h"
#include "shell/foreign_toplevel.h"
#include "shell/layer_shell.h"
#include "shell/view/close.h"
#include "shell/view/transaction_engine.h"
#include "shell/xdg/decoration.h"
#include "shell/xdg/protocols.h"
#ifdef SWEETS_HAS_XWAYLAND
#include "shell/xwayland/server.h"
#endif
#include "workspace/ext_workspace.h"
#include "workspace/special.h"

static int handle_terminate(int signal, void *data) {
	struct wl_display *wl_display = data;
	wlr_log(WLR_INFO, "caught signal %d, terminating", signal);
	wl_display_terminate(wl_display);
	return 0;
}

bool sweets_compositor_init(struct sweets_compositor *compositor) {
	compositor->wl_display = wl_display_create();
	if (!compositor->wl_display) {
		wlr_log(WLR_ERROR, "failed to create wl_display");
		return false;
	}
	compositor->event_loop =
		wl_display_get_event_loop(compositor->wl_display);
	compositor->processes =
		sweets_process_supervisor_create(compositor->event_loop);
	if (compositor->processes == NULL) {
		wlr_log(WLR_ERROR, "failed to create child-process supervisor");
		return false;
	}
	wl_list_init(&compositor->close_snapshots);
	wl_list_init(&compositor->txn_views);
	wl_list_init(&compositor->unmanaged_surfaces);

	// Load config first; a missing or broken file falls back to defaults
	// while the failure is retained for later display
	compositor->config =
		sweets_config_load_report(NULL, &compositor->config_error);
	if (compositor->config == NULL) {
		compositor->config = sweets_config_default();
	} else {
		sweets_config_error_clear(&compositor->config_error);
	}
	if (compositor->config == NULL) {
		wlr_log(WLR_ERROR, "failed to build config");
		return false;
	}
	if (!sweets_env_apply_initial(compositor->config)) {
		return false;
	}
	if (!sweets_config_watch_start(compositor)) {
		wlr_log(WLR_ERROR, "config hot reload disabled");
	}

	compositor->backend = wlr_backend_autocreate(
		compositor->event_loop, &compositor->session);
	if (!compositor->backend) {
		wlr_log(WLR_ERROR, "failed to create backend");
		return false;
	}

	// Register for outputs
	sweets_output_init(compositor);

	compositor->renderer = wlr_renderer_autocreate(compositor->backend);
	if (!compositor->renderer) {
		wlr_log(WLR_ERROR, "failed to create renderer");
		return false;
	}
	const char *radius_error = sweets_border_radius_unsupported_reason(
		compositor, compositor->config->border_radius);
	if (radius_error != NULL) {
		wlr_log(WLR_ERROR, "%s; starting with radius 0", radius_error);
		sweets_config_error_set(
			&compositor->config_error, NULL, radius_error);
		compositor->config->border_radius = 0;
	}
	if (!wlr_renderer_init_wl_display(
		    compositor->renderer, compositor->wl_display)) {
		wlr_log(WLR_ERROR, "failed to init renderer on wl_display");
		return false;
	}

	compositor->allocator = wlr_allocator_autocreate(
		compositor->backend, compositor->renderer);
	if (!compositor->allocator) {
		wlr_log(WLR_ERROR, "failed to create allocator");
		return false;
	}

	if (!sweets_compositor_globals_init(compositor) ||
		!sweets_compositor_scene_init(compositor)) {
		return false;
	}

	compositor->seat = sweets_seat_create(compositor);
	if (compositor->seat == NULL) {
		return false;
	}
	compositor->idle = sweets_idle_create(compositor);
	if (compositor->idle == NULL) {
		return false;
	}
	if (!sweets_pointer_constraints_init(compositor)) {
		return false;
	}
	if (!sweets_ime_init(compositor)) {
		return false;
	}
	if (!sweets_virtual_keyboard_init(compositor)) {
		return false;
	}
	if (!sweets_virtual_pointer_init(compositor)) {
		return false;
	}

	if (!sweets_xdg_shell_init(compositor)) {
		return false;
	}
	if (!sweets_xdg_activation_init(compositor)) {
		return false;
	}
	if (!sweets_xdg_toplevel_icon_init(compositor)) {
		return false;
	}
	if (!sweets_xdg_foreign_init(compositor)) {
		return false;
	}
	if (!sweets_layer_shell_init(compositor)) {
		return false;
	}
	if (!sweets_decoration_init(compositor)) {
		return false;
	}
	if (!sweets_foreign_toplevel_init(compositor)) {
		return false;
	}
	if (!sweets_ext_workspace_init(compositor)) {
		return false;
	}
	if (!sweets_shortcuts_inhibit_init(compositor)) {
		return false;
	}
	if (!sweets_screencapture_init(compositor)) {
		return false;
	}
	if (!sweets_toplevel_capture_init(compositor)) {
		return false;
	}
	if (!sweets_output_power_init(compositor)) {
		return false;
	}
	if (!sweets_session_lock_init(compositor)) {
		return false;
	}
#ifdef SWEETS_HAS_XWAYLAND
	// Optional: an XWayland failure must not stop the compositor
	sweets_xwayland_init(compositor);
#endif

	// Last: the global filter references every privileged global above
	if (!sweets_security_context_init(compositor)) {
		return false;
	}

	compositor->sigint_source =
		wl_event_loop_add_signal(compositor->event_loop, SIGINT,
			handle_terminate, compositor->wl_display);
	if (compositor->sigint_source == NULL) {
		wlr_log(WLR_ERROR, "failed to register SIGINT handler");
		return false;
	}
	compositor->sigterm_source =
		wl_event_loop_add_signal(compositor->event_loop, SIGTERM,
			handle_terminate, compositor->wl_display);
	if (compositor->sigterm_source == NULL) {
		wlr_log(WLR_ERROR, "failed to register SIGTERM handler");
		return false;
	}

	wlr_log(WLR_INFO, "compositor initialized in %.1f ms",
		sweets_timer_elapsed_ms(&compositor->start_time));
	return true;
}

void sweets_compositor_finish(struct sweets_compositor *compositor) {
	if (!compositor->wl_display) {
		return;
	}

	// Output destroy fires during backend teardown below
	compositor->shutting_down = true;

	sweets_config_error_notify_finish(compositor);
	sweets_session_stop(compositor);

#ifdef SWEETS_HAS_XWAYLAND
	// Destroy the X server before its clients are torn down
	sweets_xwayland_finish(compositor);
#endif

	wl_display_destroy_clients(compositor->wl_display);

	sweets_ipc_destroy(compositor->ipc);
	compositor->ipc = NULL;
	sweets_config_watch_stop(compositor);
	sweets_idle_destroy(compositor->idle);
	sweets_pointer_constraints_finish(compositor);
	sweets_virtual_keyboard_finish(compositor);
	sweets_virtual_pointer_finish(compositor);
	sweets_ime_finish(compositor);
	sweets_output_management_finish(compositor);
	sweets_output_power_finish(compositor);
	sweets_output_gamma_finish(compositor);
	sweets_session_lock_finish(compositor->session_lock);

	sweets_xdg_activation_finish(compositor);
	sweets_xdg_toplevel_icon_finish(compositor);
	sweets_xdg_foreign_finish(compositor);
	sweets_xdg_shell_finish(compositor);
	sweets_layer_shell_finish(compositor);
	sweets_decoration_finish(compositor);
	sweets_foreign_toplevel_finish(compositor);
	sweets_ext_workspace_finish(compositor);
	sweets_special_workspace_finish(compositor);
	sweets_shortcuts_inhibit_finish(compositor);
	sweets_txn_destroy(compositor);
	sweets_close_snapshots_destroy_all(compositor);

	sweets_seat_destroy(compositor->seat);
	compositor->seat = NULL;

	if (compositor->sigint_source) {
		wl_event_source_remove(compositor->sigint_source);
	}
	if (compositor->sigterm_source) {
		wl_event_source_remove(compositor->sigterm_source);
	}
	if (compositor->backend) {
		wl_list_remove(&compositor->new_output.link);
		wlr_backend_destroy(compositor->backend);
	}
	if (compositor->scene) {
		wlr_scene_node_destroy(&compositor->scene->tree.node);
	}
	if (compositor->allocator) {
		wlr_allocator_destroy(compositor->allocator);
	}
	if (compositor->renderer) {
		wlr_renderer_destroy(compositor->renderer);
	}
	sweets_process_supervisor_destroy(compositor->processes);
	compositor->processes = NULL;

	wl_display_destroy(compositor->wl_display);

	sweets_config_destroy(compositor->config);
	sweets_config_error_clear(&compositor->config_error);
}
