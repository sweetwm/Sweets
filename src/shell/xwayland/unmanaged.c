#include <stdlib.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/util/log.h>
#include <wlr/xwayland.h>

#include "compositor/compositor.h"
#include "input/input.h"
#include "shell/view/view.h"
#include "shell/xwayland/unmanaged.h"
#include "shell/xwayland/view.h"

// Override-redirect X11 surfaces: menus, tooltips, DnD icons, and other
// self-positioned windows. No border, no tiling, always above the toplevels
struct sweets_xwayland_unmanaged {
	struct sweets_compositor *compositor;
	struct wlr_xwayland_surface *xsurface;
	struct wl_list link; // compositor->unmanaged_surfaces
	struct wlr_scene_surface *scene_surface; // NULL until mapped
	bool ever_grabbed_focus;
	bool associated; // map/unmap listeners are wired

	struct wl_listener associate;
	struct wl_listener dissociate;
	struct wl_listener destroy;
	struct wl_listener request_configure;
	struct wl_listener request_activate;
	struct wl_listener set_override_redirect;
	struct wl_listener grab_focus;

	// Valid only while mapped (between map and unmap)
	struct wl_listener set_geometry;

	// wl_surface events, connected only between associate and dissociate
	struct wl_listener map;
	struct wl_listener unmap;
};

static void unmanaged_destroy(struct sweets_xwayland_unmanaged *unmanaged);
static void unmanaged_unmap(struct sweets_xwayland_unmanaged *unmanaged);
static void handle_set_geometry(struct wl_listener *listener, void *data);

static bool wants_focus(struct wlr_xwayland_surface *xs) {
	return wlr_xwayland_surface_override_redirect_wants_focus(xs);
}

// On unmap, hand focus to the newest other unmanaged surface that wants it,
// else fall back to the active view
static void focus_next_surface(struct sweets_xwayland_unmanaged *closing) {
	struct sweets_compositor *compositor = closing->compositor;
	struct sweets_xwayland_unmanaged *u;
	wl_list_for_each_reverse (u, &compositor->unmanaged_surfaces, link) {
		if (wants_focus(u->xsurface) || u->ever_grabbed_focus) {
			sweets_seat_focus_surface(
				compositor->seat, u->xsurface->surface);
			return;
		}
	}
	sweets_view_focus_active(compositor);
}

static void unmanaged_map(struct sweets_xwayland_unmanaged *unmanaged) {
	struct sweets_compositor *compositor = unmanaged->compositor;
	struct wlr_xwayland_surface *xs = unmanaged->xsurface;

	// Newest on top
	wl_list_insert(&compositor->unmanaged_surfaces, &unmanaged->link);
	unmanaged->set_geometry.notify = handle_set_geometry;
	wl_signal_add(&xs->events.set_geometry, &unmanaged->set_geometry);

	unmanaged->scene_surface = wlr_scene_surface_create(
		compositor->unmanaged_tree, xs->surface);
	if (unmanaged->scene_surface == NULL) {
		wlr_log(WLR_ERROR, "failed to create unmanaged scene surface");
		wl_list_remove(&unmanaged->link);
		wl_list_remove(&unmanaged->set_geometry.link);
		return;
	}
	wlr_scene_node_set_position(
		&unmanaged->scene_surface->buffer->node, xs->x, xs->y);

	if (wants_focus(xs) || unmanaged->ever_grabbed_focus) {
		sweets_seat_focus_surface(compositor->seat, xs->surface);
	}
	sweets_cursor_refresh_focus(compositor->seat);
}

static void handle_map(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_unmanaged *unmanaged =
		wl_container_of(listener, unmanaged, map);
	unmanaged_map(unmanaged);
}

static void unmanaged_unmap(struct sweets_xwayland_unmanaged *unmanaged) {
	struct sweets_compositor *compositor = unmanaged->compositor;
	struct wlr_xwayland_surface *xs = unmanaged->xsurface;
	if (unmanaged->scene_surface == NULL) {
		return;
	}

	wl_list_remove(&unmanaged->link);
	wl_list_remove(&unmanaged->set_geometry.link);
	wlr_scene_node_destroy(&unmanaged->scene_surface->buffer->node);
	unmanaged->scene_surface = NULL;

	sweets_cursor_refresh_focus(compositor->seat);

	struct wlr_seat *wlr_seat = compositor->seat->wlr_seat;
	if (wlr_seat->keyboard_state.focused_surface == xs->surface) {
		focus_next_surface(unmanaged);
	}
}

static void handle_unmap(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_unmanaged *unmanaged =
		wl_container_of(listener, unmanaged, unmap);
	unmanaged_unmap(unmanaged);
}

static void unmanaged_associate(struct sweets_xwayland_unmanaged *unmanaged) {
	struct wlr_xwayland_surface *xs = unmanaged->xsurface;

	unmanaged->map.notify = handle_map;
	wl_signal_add(&xs->surface->events.map, &unmanaged->map);
	unmanaged->unmap.notify = handle_unmap;
	wl_signal_add(&xs->surface->events.unmap, &unmanaged->unmap);
	unmanaged->associated = true;
}

static void handle_associate(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_unmanaged *unmanaged =
		wl_container_of(listener, unmanaged, associate);
	unmanaged_associate(unmanaged);
}

static void handle_dissociate(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_unmanaged *unmanaged =
		wl_container_of(listener, unmanaged, dissociate);
	wl_list_remove(&unmanaged->map.link);
	wl_list_remove(&unmanaged->unmap.link);
	unmanaged->associated = false;
}

static void handle_grab_focus(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_unmanaged *unmanaged =
		wl_container_of(listener, unmanaged, grab_focus);
	unmanaged->ever_grabbed_focus = true;
	if (unmanaged->scene_surface != NULL) {
		sweets_seat_focus_surface(unmanaged->compositor->seat,
			unmanaged->xsurface->surface);
	}
}

static void handle_request_configure(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_unmanaged *unmanaged =
		wl_container_of(listener, unmanaged, request_configure);
	struct wlr_xwayland_surface_configure_event *event = data;
	struct wlr_xwayland_surface *xs = unmanaged->xsurface;

	// Pre-map clients need an answer or they stay at placeholder geometry
	wlr_xwayland_surface_configure(
		xs, event->x, event->y, event->width, event->height);
	if (unmanaged->scene_surface != NULL) {
		wlr_scene_node_set_position(
			&unmanaged->scene_surface->buffer->node, event->x,
			event->y);
		sweets_cursor_refresh_focus(unmanaged->compositor->seat);
	}
}

static void handle_set_geometry(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_unmanaged *unmanaged =
		wl_container_of(listener, unmanaged, set_geometry);
	struct wlr_xwayland_surface *xs = unmanaged->xsurface;
	if (unmanaged->scene_surface != NULL) {
		wlr_scene_node_set_position(
			&unmanaged->scene_surface->buffer->node, xs->x, xs->y);
		sweets_cursor_refresh_focus(unmanaged->compositor->seat);
	}
}

static void handle_request_activate(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_unmanaged *unmanaged =
		wl_container_of(listener, unmanaged, request_activate);
	struct sweets_compositor *compositor = unmanaged->compositor;
	struct wlr_xwayland_surface *xs = unmanaged->xsurface;
	if (xs->surface == NULL || !xs->surface->mapped) {
		return;
	}
	// Deny cross-client focus steal: only honor the request when no other X
	// client currently holds focus (same-pid activations stay allowed)
	struct wlr_surface *focused =
		compositor->seat->wlr_seat->keyboard_state.focused_surface;
	if (focused != NULL) {
		struct wlr_xwayland_surface *fs =
			wlr_xwayland_surface_try_from_wlr_surface(focused);
		if (fs != NULL && fs->pid != xs->pid) {
			return;
		}
	}
	sweets_seat_focus_surface(compositor->seat, xs->surface);
}

static void handle_set_override_redirect(
	struct wl_listener *listener, void *data) {
	struct sweets_xwayland_unmanaged *unmanaged =
		wl_container_of(listener, unmanaged, set_override_redirect);
	struct sweets_compositor *compositor = unmanaged->compositor;
	struct wlr_xwayland_surface *xs = unmanaged->xsurface;

	bool mapped = xs->surface != NULL && xs->surface->mapped;
	if (mapped) {
		unmanaged_unmap(unmanaged);
	}
	unmanaged_destroy(unmanaged);
	// unmanaged is freed here on
	sweets_xwayland_view_create(compositor, xs, mapped);
}

static void unmanaged_destroy(struct sweets_xwayland_unmanaged *unmanaged) {
	// dissociate normally ran first; clean up surface listeners otherwise
	if (unmanaged->associated) {
		wl_list_remove(&unmanaged->map.link);
		wl_list_remove(&unmanaged->unmap.link);
	}
	wl_list_remove(&unmanaged->associate.link);
	wl_list_remove(&unmanaged->dissociate.link);
	wl_list_remove(&unmanaged->destroy.link);
	wl_list_remove(&unmanaged->request_configure.link);
	wl_list_remove(&unmanaged->request_activate.link);
	wl_list_remove(&unmanaged->set_override_redirect.link);
	wl_list_remove(&unmanaged->grab_focus.link);
	free(unmanaged);
}

static void handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_xwayland_unmanaged *unmanaged =
		wl_container_of(listener, unmanaged, destroy);
	unmanaged_destroy(unmanaged);
}

void sweets_xwayland_unmanaged_create(struct sweets_compositor *compositor,
	struct wlr_xwayland_surface *xsurface, bool mapped) {
	struct sweets_xwayland_unmanaged *unmanaged =
		calloc(1, sizeof(*unmanaged));
	if (unmanaged == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate unmanaged surface");
		return;
	}
	unmanaged->compositor = compositor;
	unmanaged->xsurface = xsurface;
	// Unmanaged surfaces leave xsurface->data NULL (it means a managed
	// view)

	unmanaged->associate.notify = handle_associate;
	wl_signal_add(&xsurface->events.associate, &unmanaged->associate);
	unmanaged->dissociate.notify = handle_dissociate;
	wl_signal_add(&xsurface->events.dissociate, &unmanaged->dissociate);
	unmanaged->destroy.notify = handle_destroy;
	wl_signal_add(&xsurface->events.destroy, &unmanaged->destroy);
	unmanaged->request_configure.notify = handle_request_configure;
	wl_signal_add(&xsurface->events.request_configure,
		&unmanaged->request_configure);
	unmanaged->request_activate.notify = handle_request_activate;
	wl_signal_add(&xsurface->events.request_activate,
		&unmanaged->request_activate);
	unmanaged->set_override_redirect.notify = handle_set_override_redirect;
	wl_signal_add(&xsurface->events.set_override_redirect,
		&unmanaged->set_override_redirect);
	unmanaged->grab_focus.notify = handle_grab_focus;
	wl_signal_add(&xsurface->events.grab_focus, &unmanaged->grab_focus);

	// On an override-redirect transition the surface is already associated
	// (and possibly mapped); replay those steps the normal flow would emit
	if (xsurface->surface != NULL) {
		unmanaged_associate(unmanaged);
	}
	if (mapped) {
		unmanaged_map(unmanaged);
	}
}
