#ifndef SWEETS_IME_INTERNAL_H
#define SWEETS_IME_INTERNAL_H

#include <stdbool.h>
#include <wayland-server-core.h>

struct sweets_seat;
struct wlr_input_method_v2;
struct wlr_input_popup_surface_v2;
struct wlr_scene_tree;
struct wlr_surface;
struct wlr_text_input_v3;

struct sweets_ime_text_input {
	struct wl_list link; // sweets_ime.text_inputs
	struct sweets_ime *ime;
	struct wlr_text_input_v3 *input;

	struct wl_listener enable;
	struct wl_listener commit;
	struct wl_listener disable;
	struct wl_listener destroy;
};

struct sweets_ime_popup {
	struct wl_list link; // sweets_ime.popups
	struct sweets_ime *ime;
	struct wlr_input_popup_surface_v2 *popup_surface;
	struct wlr_scene_tree *tree;

	struct wl_listener commit;
	struct wl_listener destroy;
};

struct sweets_ime {
	struct sweets_seat *seat;
	struct wl_list text_inputs;
	struct wl_list popups;
	struct wlr_scene_tree *popup_tree;
	struct wlr_input_method_v2 *input_method;
	struct wlr_surface *focused_surface;
	struct sweets_ime_text_input *active_text_input;

	struct wl_listener new_text_input;
	struct wl_listener new_input_method;
	struct wl_listener input_method_commit;
	struct wl_listener input_method_grab_keyboard;
	struct wl_listener input_method_new_popup_surface;
	struct wl_listener input_method_destroy;
	struct wl_listener keyboard_grab_destroy;
	struct wl_listener focused_surface_destroy;

	bool keyboard_grab_destroy_attached;
	bool focused_surface_destroy_attached;
	bool manager_listeners_attached;
};

void sweets_ime_raise_popup_tree(struct sweets_ime *ime);
void sweets_ime_popups_update(struct sweets_ime *ime);
void sweets_ime_popups_finish(struct sweets_ime *ime);
void sweets_ime_popup_handle_new(struct wl_listener *listener, void *data);

#endif
