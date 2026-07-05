#include "compositor/compositor.h"

#include <signal.h>
#include <stdlib.h>
#include <wlr/backend.h>
#include <wlr/render/allocator.h>
#include <wlr/render/wlr_renderer.h>
#include <wlr/types/wlr_alpha_modifier_v1.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_content_type_v1.h>
#include <wlr/types/wlr_data_device.h>
#include <wlr/types/wlr_fractional_scale_v1.h>
#include <wlr/types/wlr_linux_drm_syncobj_v1.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_presentation_time.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_single_pixel_buffer_v1.h>
#include <wlr/types/wlr_subcompositor.h>
#include <wlr/types/wlr_tablet_v2.h>
#include <wlr/types/wlr_viewporter.h>
#include <wlr/types/wlr_xdg_output_v1.h>
#include <wlr/util/log.h>

#include "capture/screencapture.h"
#include "capture/toplevel_capture.h"
#include "compositor/security_context.h"
#include "config/config.h"
#include "config/reload.h"
#include "diagnostics/timing.h"
#include "input/input.h"
#include "input/protocols/ime.h"
#include "input/protocols/pointer_constraints.h"
#include "input/protocols/selection.h"
#include "input/protocols/shortcuts_inhibit.h"
#include "input/protocols/virtual_keyboard.h"
#include "input/protocols/virtual_pointer.h"
#include "ipc/ipc.h"
#include "notify/config_error.h"
#include "output/gamma.h"
#include "output/management.h"
#include "output/output.h"
#include "output/power.h"
#include "output/tearing.h"
#include "process/startup.h"
#include "scene/background.h"
#include "scene/color_management.h"
#include "session/idle.h"
#include "session/lock.h"
#include "session/session.h"
#include "shell/foreign_toplevel.h"
#include "shell/layer_shell.h"
#include "shell/view/close.h"
#include "shell/view/transaction_engine.h"
#include "shell/xdg/activation.h"
#include "shell/xdg/decoration.h"
#include "shell/xdg/foreign.h"
#include "shell/xdg/shell.h"
#include "shell/xdg/toplevel_icon.h"
#ifdef SWEETS_HAS_XWAYLAND
#include "shell/xwayland/server.h"
#endif
#include "workspace/ext_workspace.h"
#include "workspace/special.h"

// wl_compositor global version advertised to clients
#define SWEETS_WLR_COMPOSITOR_VERSION 6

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
	if (!sweets_config_apply_env(compositor->config)) {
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

	// Core globals
	compositor->wlr_compositor =
		wlr_compositor_create(compositor->wl_display,
			SWEETS_WLR_COMPOSITOR_VERSION, compositor->renderer);
	compositor->subcompositor =
		wlr_subcompositor_create(compositor->wl_display);
	compositor->data_device_manager =
		wlr_data_device_manager_create(compositor->wl_display);
	if (compositor->data_device_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create data-device manager");
		return false;
	}
	if (!sweets_selection_init(compositor)) {
		return false;
	}
	compositor->tablet_manager =
		wlr_tablet_v2_create(compositor->wl_display);
	if (compositor->tablet_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create tablet-v2 manager");
		return false;
	}

	wlr_viewporter_create(compositor->wl_display);
	wlr_fractional_scale_manager_v1_create(compositor->wl_display, 1);
	if (wlr_single_pixel_buffer_manager_v1_create(compositor->wl_display) ==
		NULL) {
		wlr_log(WLR_ERROR,
			"failed to create single-pixel-buffer manager");
		return false;
	}
	// alpha-modifier: scene graph applies per-surface opacity automatically
	if (wlr_alpha_modifier_v1_create(compositor->wl_display) == NULL) {
		wlr_log(WLR_ERROR, "failed to create alpha-modifier manager");
		return false;
	}
	// presentation-time: scene graph sends feedback automatically
	if (!wlr_presentation_create(
		    compositor->wl_display, compositor->backend, 2)) {
		wlr_log(WLR_ERROR,
			"failed to create presentation-time manager");
		return false;
	}
	if (!sweets_tearing_init(compositor)) {
		return false;
	}
	compositor->content_type_manager =
		wlr_content_type_manager_v1_create(compositor->wl_display, 1);
	if (compositor->content_type_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create content-type manager");
		return false;
	}

	int drm_fd = wlr_renderer_get_drm_fd(compositor->renderer);
	if (compositor->config->explicit_sync && drm_fd >= 0 &&
		compositor->renderer->features.timeline &&
		compositor->backend->features.timeline) {
		if (wlr_linux_drm_syncobj_manager_v1_create(
			    compositor->wl_display, 1, drm_fd) == NULL) {
			wlr_log(WLR_ERROR,
				"failed to create linux-drm-syncobj manager");
		}
	} else if (!compositor->config->explicit_sync) {
		wlr_log(WLR_INFO, "explicit sync disabled by config");
	}

	compositor->output_layout =
		wlr_output_layout_create(compositor->wl_display);
	// xdg-output: lets bars enumerate output geometry
	wlr_xdg_output_manager_v1_create(
		compositor->wl_display, compositor->output_layout);
	if (!sweets_output_management_init(compositor)) {
		return false;
	}

	compositor->scene = wlr_scene_create();
	compositor->scene_layout = wlr_scene_attach_output_layout(
		compositor->scene, compositor->output_layout);
	if (!sweets_output_gamma_init(compositor)) {
		return false;
	}
	// color-management-v1: scene handles conversion + surface feedback
	if (!sweets_color_management_init(compositor)) {
		return false;
	}

	// Solid background fill sits below the layer trees
	if (!sweets_background_create(compositor)) {
		wlr_log(WLR_ERROR, "failed to create background");
		return false;
	}

	compositor->layer_trees[0] =
		wlr_scene_tree_create(&compositor->scene->tree);
	compositor->layer_trees[1] =
		wlr_scene_tree_create(&compositor->scene->tree);
	compositor->normal_tree =
		wlr_scene_tree_create(&compositor->scene->tree);
	compositor->float_tree =
		wlr_scene_tree_create(&compositor->scene->tree);
	compositor->layer_trees[2] =
		wlr_scene_tree_create(&compositor->scene->tree);
	if (!sweets_special_workspace_init(compositor)) {
		return false;
	}
	compositor->layer_trees[3] =
		wlr_scene_tree_create(&compositor->scene->tree);
	// above every layer so a bottom/background panel's menu is not occluded
	compositor->layer_popup_tree =
		wlr_scene_tree_create(&compositor->scene->tree);
	compositor->fullscreen_tree =
		wlr_scene_tree_create(&compositor->scene->tree);
	compositor->unmanaged_tree =
		wlr_scene_tree_create(&compositor->scene->tree);
	compositor->session_lock_tree =
		wlr_scene_tree_create(&compositor->scene->tree);
	wlr_scene_node_set_enabled(&compositor->session_lock_tree->node, false);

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
	compositor->sigterm_source =
		wl_event_loop_add_signal(compositor->event_loop, SIGTERM,
			handle_terminate, compositor->wl_display);

	wlr_log(WLR_INFO, "compositor initialized in %.1f ms",
		sweets_timer_elapsed_ms(&compositor->start_time));
	return true;
}

bool sweets_compositor_start(struct sweets_compositor *compositor) {
	compositor->socket = wl_display_add_socket_auto(compositor->wl_display);
	if (!compositor->socket) {
		wlr_log(WLR_ERROR, "failed to open wayland socket");
		return false;
	}

	if (!wlr_backend_start(compositor->backend)) {
		wlr_log(WLR_ERROR, "failed to start backend");
		return false;
	}

	setenv("WAYLAND_DISPLAY", compositor->socket, true);
	wlr_log(WLR_INFO, "ready on WAYLAND_DISPLAY=%s in %.1f ms",
		compositor->socket,
		sweets_timer_elapsed_ms(&compositor->start_time));

	sweets_session_start(compositor);

	compositor->ipc = sweets_ipc_create(compositor);
	sweets_startup_run(compositor->config);
	// Socket and WAYLAND_DISPLAY are up: surface any startup config error
	sweets_config_error_notify(compositor);
	return true;
}

void sweets_compositor_run(struct sweets_compositor *compositor) {
	wl_display_run(compositor->wl_display);
}

void sweets_compositor_finish(struct sweets_compositor *compositor) {
	if (!compositor->wl_display) {
		return;
	}

	// Output destroy fires during backend teardown below
	compositor->shutting_down = true;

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

	wl_display_destroy(compositor->wl_display);

	sweets_config_destroy(compositor->config);
	sweets_config_error_clear(&compositor->config_error);
	sweets_config_error_notify_finish(compositor);
}
