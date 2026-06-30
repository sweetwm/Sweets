#include "input/protocols/ime_internal.h"

#include <stdlib.h>
#include <wlr/types/wlr_input_method_v2.h>
#include <wlr/types/wlr_layer_shell_v1.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_text_input_v3.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "input/input.h"
#include "output/output.h"
#include "workspace/workspace.h"

void sweets_ime_raise_popup_tree(struct sweets_ime *ime) {
	if (ime->popup_tree == NULL) {
		return;
	}
	wlr_scene_node_raise_to_top(&ime->popup_tree->node);
	if (ime->seat->compositor->session_lock_tree != NULL) {
		wlr_scene_node_raise_to_top(
			&ime->seat->compositor->session_lock_tree->node);
	}
}

static struct sweets_output *output_at_box(
	struct sweets_compositor *compositor, const struct wlr_box *box) {
	struct wlr_output *wlr_output = wlr_output_layout_output_at(
		compositor->output_layout, box->x, box->y);
	if (wlr_output == NULL) {
		return sweets_output_current(compositor);
	}
	return sweets_output_from_wlr(compositor, wlr_output);
}

static bool focused_surface_origin(
	struct sweets_ime *ime, int *lx, int *ly, struct wlr_box *cursor_rect) {
	struct wlr_surface *surface = ime->focused_surface;
	if (surface == NULL) {
		return false;
	}

	struct wlr_xdg_surface *xdg_surface =
		wlr_xdg_surface_try_from_wlr_surface(surface);
	struct wlr_layer_surface_v1 *layer_surface =
		wlr_layer_surface_v1_try_from_wlr_surface(surface);
	struct wlr_scene_tree *tree = NULL;
	if (xdg_surface != NULL) {
		tree = xdg_surface->data;
	} else if (layer_surface != NULL) {
		tree = layer_surface->surface->data;
	}
	if (tree == NULL || !wlr_scene_node_coords(&tree->node, lx, ly)) {
		return false;
	}
	if (xdg_surface != NULL) {
		cursor_rect->x -= xdg_surface->geometry.x;
		cursor_rect->y -= xdg_surface->geometry.y;
	}
	return true;
}

static void update_popup_position(struct sweets_ime_popup *popup) {
	struct sweets_ime *ime = popup->ime;
	if (ime->active_text_input == NULL || ime->focused_surface == NULL ||
		!popup->popup_surface->surface->mapped) {
		return;
	}

	struct wlr_text_input_v3 *input = ime->active_text_input->input;
	struct wlr_box cursor_rect = {0};
	if (input->current.features &
		WLR_TEXT_INPUT_V3_FEATURE_CURSOR_RECTANGLE) {
		cursor_rect = input->current.cursor_rectangle;
	}
	int lx = 0;
	int ly = 0;
	if (!focused_surface_origin(ime, &lx, &ly, &cursor_rect)) {
		return;
	}
	cursor_rect.x += lx;
	cursor_rect.y += ly;

	struct sweets_output *output =
		output_at_box(ime->seat->compositor, &cursor_rect);
	if (output == NULL) {
		return;
	}
	struct wlr_box output_box;
	wlr_output_layout_get_box(ime->seat->compositor->output_layout,
		output->wlr_output, &output_box);

	struct wlr_xdg_positioner_rules rules = {
		.anchor_rect = cursor_rect,
		.anchor = XDG_POSITIONER_ANCHOR_BOTTOM_LEFT,
		.gravity = XDG_POSITIONER_GRAVITY_BOTTOM_RIGHT,
		// NOLINTBEGIN(clang-analyzer-optin.core.EnumCastOutOfRange)
		.constraint_adjustment =
			(enum xdg_positioner_constraint_adjustment)(
				XDG_POSITIONER_CONSTRAINT_ADJUSTMENT_FLIP_Y |
				XDG_POSITIONER_CONSTRAINT_ADJUSTMENT_SLIDE_X),
		// NOLINTEND(clang-analyzer-optin.core.EnumCastOutOfRange)
		.size =
			{
				.width = popup->popup_surface->surface->current
					.width,
				.height = popup->popup_surface->surface->current
					.height,
			},
	};
	struct wlr_box popup_box;
	wlr_xdg_positioner_rules_get_geometry(&rules, &popup_box);
	wlr_xdg_positioner_rules_unconstrain_box(
		&rules, &output_box, &popup_box);

	wlr_scene_node_set_position(
		&popup->tree->node, popup_box.x, popup_box.y);
	sweets_ime_raise_popup_tree(ime);

	struct wlr_box popup_local = {
		.x = cursor_rect.x - popup_box.x,
		.y = cursor_rect.y - popup_box.y,
		.width = cursor_rect.width,
		.height = cursor_rect.height,
	};
	wlr_input_popup_surface_v2_send_text_input_rectangle(
		popup->popup_surface, &popup_local);
}

void sweets_ime_popups_update(struct sweets_ime *ime) {
	struct sweets_ime_popup *popup;
	wl_list_for_each (popup, &ime->popups, link) {
		update_popup_position(popup);
	}
}

static void popup_handle_commit(struct wl_listener *listener, void *data) {
	struct sweets_ime_popup *popup =
		wl_container_of(listener, popup, commit);
	update_popup_position(popup);
}

static void popup_handle_destroy(struct wl_listener *listener, void *data) {
	struct sweets_ime_popup *popup =
		wl_container_of(listener, popup, destroy);
	wlr_scene_node_destroy(&popup->tree->node);
	wl_list_remove(&popup->commit.link);
	wl_list_remove(&popup->destroy.link);
	wl_list_remove(&popup->link);
	free(popup);
}

void sweets_ime_popup_handle_new(struct wl_listener *listener, void *data) {
	struct sweets_ime *ime =
		wl_container_of(listener, ime, input_method_new_popup_surface);
	struct wlr_input_popup_surface_v2 *popup_surface = data;

	struct sweets_ime_popup *popup = calloc(1, sizeof(*popup));
	if (popup == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate input method popup");
		return;
	}
	popup->ime = ime;
	popup->popup_surface = popup_surface;
	popup->tree = wlr_scene_subsurface_tree_create(
		ime->popup_tree, popup_surface->surface);
	if (popup->tree == NULL) {
		free(popup);
		wlr_log(WLR_ERROR, "failed to create input method popup scene");
		return;
	}
	popup->commit.notify = popup_handle_commit;
	wl_signal_add(&popup_surface->surface->events.commit, &popup->commit);
	popup->destroy.notify = popup_handle_destroy;
	wl_signal_add(&popup_surface->events.destroy, &popup->destroy);
	wl_list_insert(&ime->popups, &popup->link);
	update_popup_position(popup);
}

void sweets_ime_popups_finish(struct sweets_ime *ime) {
	struct sweets_ime_popup *popup, *tmp;
	wl_list_for_each_safe (popup, tmp, &ime->popups, link) {
		wlr_scene_node_destroy(&popup->tree->node);
		wl_list_remove(&popup->commit.link);
		wl_list_remove(&popup->destroy.link);
		wl_list_remove(&popup->link);
		free(popup);
	}
}
