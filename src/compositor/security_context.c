#include "compositor/security_context.h"

#include <wayland-server-core.h>
#include <wlr/types/wlr_data_control_v1.h>
#include <wlr/types/wlr_ext_data_control_v1.h>
#include <wlr/types/wlr_ext_foreign_toplevel_list_v1.h>
#include <wlr/types/wlr_ext_image_capture_source_v1.h>
#include <wlr/types/wlr_ext_image_copy_capture_v1.h>
#include <wlr/types/wlr_ext_workspace_v1.h>
#include <wlr/types/wlr_foreign_toplevel_management_v1.h>
#include <wlr/types/wlr_gamma_control_v1.h>
#include <wlr/types/wlr_input_method_v2.h>
#include <wlr/types/wlr_keyboard_shortcuts_inhibit_v1.h>
#include <wlr/types/wlr_layer_shell_v1.h>
#include <wlr/types/wlr_output_management_v1.h>
#include <wlr/types/wlr_output_power_management_v1.h>
#include <wlr/types/wlr_screencopy_v1.h>
#include <wlr/types/wlr_security_context_v1.h>
#include <wlr/types/wlr_virtual_keyboard_v1.h>
#include <wlr/types/wlr_virtual_pointer_v1.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "session/lock.h"
#ifdef SWEETS_HAS_XWAYLAND
#include "shell/xwayland/server.h"
#endif

static bool is_privileged(
	const struct sweets_compositor *c, const struct wl_global *global) {
	struct wl_global *lock = sweets_session_lock_global(c);
	return global == c->foreign_toplevel_manager->global ||
	       global == c->ext_foreign_toplevel_list->global ||
	       global == c->foreign_toplevel_capture_manager->global ||
	       global == c->screencopy_manager->global ||
	       global == c->ext_image_copy_capture_manager->global ||
	       global == c->data_control_manager->global ||
	       global == c->ext_data_control_manager->global ||
	       global == c->gamma_control_manager->global ||
	       global == c->layer_shell->global ||
	       global == c->shortcuts_inhibit_manager->global ||
	       global == c->virtual_keyboard_manager->global ||
	       global == c->virtual_pointer_manager->global ||
	       global == c->input_method_manager->global ||
	       global == c->output_manager->global ||
	       global == c->output_power_manager->global ||
	       global == c->ext_workspace_manager->global ||
	       global == c->security_context_manager->global ||
	       (lock != NULL && global == lock);
}

static bool filter_global(const struct wl_client *client,
	const struct wl_global *global, void *data) {
	struct sweets_compositor *compositor = data;

#ifdef SWEETS_HAS_XWAYLAND
	// The xwayland shell is only ever for Xwayland's own server client
	struct wl_global *xwl_shell = sweets_xwayland_shell_global(compositor);
	if (xwl_shell != NULL && global == xwl_shell) {
		return sweets_xwayland_is_server_client(compositor, client);
	}
#endif

	if (!is_privileged(compositor, global)) {
		return true;
	}
	// A sandboxed client carries a security context; deny it the privileged
	// global, otherwise allow
	return wlr_security_context_manager_v1_lookup_client(
		       compositor->security_context_manager,
		       (struct wl_client *)client) == NULL;
}

bool sweets_security_context_init(struct sweets_compositor *compositor) {
	compositor->security_context_manager =
		wlr_security_context_manager_v1_create(compositor->wl_display);
	if (compositor->security_context_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create security context manager");
		return false;
	}
	wl_display_set_global_filter(
		compositor->wl_display, filter_global, compositor);
	return true;
}
