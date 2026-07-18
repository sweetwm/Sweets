#include <stdlib.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/box.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "shell/xdg/popup.h"

// A scene-graph popup
struct sweets_popup {
	struct wlr_xdg_popup *xdg_popup;
	struct wlr_scene_tree *scene_tree;
	struct wlr_box
		box; // output geometry in this popup's surface-local coords

	struct wl_listener commit;
	struct wl_listener reposition;
	struct wl_listener new_popup;
	struct wl_listener destroy;
};

static struct sweets_popup *create_popup(struct wlr_xdg_popup *xdg_popup,
	struct wlr_scene_tree *parent_tree, struct wlr_box box);

// Reposition the popup to stay on its output
// Configure explicitly when no output box is known
static void unconstrain(struct sweets_popup *popup) {
	if (popup->box.width > 0 && popup->box.height > 0) {
		wlr_xdg_popup_unconstrain_from_box(
			popup->xdg_popup, &popup->box);
	} else {
		wlr_xdg_surface_schedule_configure(popup->xdg_popup->base);
	}
}

static void popup_handle_commit(struct wl_listener *listener, void *data) {
	struct sweets_popup *popup = wl_container_of(listener, popup, commit);
	// Position and send the first configure so the client can map
	if (popup->xdg_popup->base->initial_commit) {
		unconstrain(popup);
	}
}

static void popup_handle_reposition(struct wl_listener *listener, void *data) {
	struct sweets_popup *popup =
		wl_container_of(listener, popup, reposition);
	unconstrain(popup);
}

static void popup_handle_new_popup(struct wl_listener *listener, void *data) {
	struct sweets_popup *popup =
		wl_container_of(listener, popup, new_popup);
	struct wlr_xdg_popup *child = data;
	create_popup(child, popup->scene_tree, popup->box);
}

static void popup_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_popup *popup = wl_container_of(listener, popup, destroy);
	wl_list_remove(&popup->commit.link);
	wl_list_remove(&popup->reposition.link);
	wl_list_remove(&popup->new_popup.link);
	wl_list_remove(&popup->destroy.link);
	free(popup);
}

static struct sweets_popup *create_popup(struct wlr_xdg_popup *xdg_popup,
	struct wlr_scene_tree *parent_tree, struct wlr_box box) {
	struct sweets_popup *popup = calloc(1, sizeof(*popup));
	if (popup == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate popup");
		return NULL;
	}
	popup->xdg_popup = xdg_popup;
	popup->box = box;
	popup->scene_tree =
		wlr_scene_xdg_surface_create(parent_tree, xdg_popup->base);
	if (popup->scene_tree == NULL) {
		wlr_log(WLR_ERROR, "failed to create popup scene tree");
		free(popup);
		return NULL;
	}
#ifdef SWEETS_RADIUS_SPIKE
	// Popups are outside the rounded toplevel shape
	wlr_scene_tree_set_rounded_clip(popup->scene_tree, NULL, 0.0f);
#endif
	// Lets nested popups resolve this tree as their parent
	xdg_popup->base->data = popup->scene_tree;

	popup->commit.notify = popup_handle_commit;
	wl_signal_add(&xdg_popup->base->surface->events.commit, &popup->commit);
	popup->reposition.notify = popup_handle_reposition;
	wl_signal_add(&xdg_popup->events.reposition, &popup->reposition);
	popup->new_popup.notify = popup_handle_new_popup;
	wl_signal_add(&xdg_popup->base->events.new_popup, &popup->new_popup);
	popup->destroy.notify = popup_handle_destroy;
	wl_signal_add(&xdg_popup->events.destroy, &popup->destroy);
	return popup;
}

void sweets_popup_create(struct sweets_compositor *compositor,
	struct wlr_xdg_popup *xdg_popup, struct wlr_scene_tree *parent_tree,
	struct wlr_output *output) {
	struct wlr_box box = {0};
	if (output != NULL) {
		wlr_output_layout_get_box(
			compositor->output_layout, output, &box);
	}
	// Express the output box in the parent surface's local coordinates so
	// the positioner can keep the whole popup chain on that output
	int lx = 0, ly = 0;
	wlr_scene_node_coords(&parent_tree->node, &lx, &ly);
	box.x -= lx;
	box.y -= ly;
	create_popup(xdg_popup, parent_tree, box);
}

void sweets_layer_popup_create(struct sweets_compositor *compositor,
	struct wlr_xdg_popup *xdg_popup, struct wlr_scene_tree *owner_tree,
	struct wlr_output *output) {
	int lx = 0, ly = 0;
	wlr_scene_node_coords(&owner_tree->node, &lx, &ly);
	wlr_scene_node_set_position(
		&compositor->layer_popup_tree->node, lx, ly);
	sweets_popup_create(
		compositor, xdg_popup, compositor->layer_popup_tree, output);
}
