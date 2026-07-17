#ifndef SWEETS_INPUT_H
#define SWEETS_INPUT_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <wayland-server-core.h>
#include <xkbcommon/xkbcommon.h>

#include "config/config.h"
#include "input/seat/grab.h"

struct sweets_compositor;
struct sweets_gestures;
struct sweets_ime;
struct sweets_output;
struct sweets_view;
struct wlr_input_device;
struct wlr_pointer_constraint_v1;
struct wlr_surface;
struct wlr_tablet_pad;
struct wlr_tablet_tool;
struct wlr_tablet_tool_axis_event;
struct wlr_tablet_v2_tablet;
struct wlr_tablet_v2_tablet_pad;
struct wlr_tablet_v2_tablet_tool;

// The seat aggregates all input for one logical user
struct sweets_seat {
	struct sweets_compositor *compositor;
	struct wlr_seat *wlr_seat;

	struct wlr_cursor *cursor;
	struct wlr_xcursor_manager *xcursor_manager;
	bool cursor_hidden;
	struct wl_event_source *cursor_default_timer;

	struct wl_list keyboards;	     // sweets_keyboard.link
	struct wl_list pointers;	     // sweets_pointer.link
	struct wl_list touches;		     // sweets_touch.link
	struct wl_list touch_points;	     // sweets_touch_point.link
	struct wl_list tablets;		     // sweets_tablet.link
	struct wl_list tablet_pads;	     // sweets_tablet_pad.link
	struct wl_list switches;	     // sweets_switch.link
	struct wl_list shortcuts_inhibitors; // sweets_shortcuts_inhibitor.link
	struct wl_list pointer_constraints;  // sweets_pointer_constraint.link
	struct wlr_pointer_constraint_v1 *active_pointer_constraint;
	struct sweets_gestures
		*gestures; // touchpad swipe/pinch/hold forwarding
	struct sweets_ime *ime;

	struct sweets_grab grab; // active interactive move/resize, if any

	struct {
		bool active;
		struct wlr_scene_tree *icons; // drag icon surfaces, topmost
		struct wl_listener request_start;
		struct wl_listener start;
		struct wl_listener destroy; // on wlr_drag, only while active
	} drag;

	struct {
		uint32_t modifiers[SWEETS_MAX_KEY_SEQUENCE_STEPS];
		xkb_keysym_t keysyms[SWEETS_MAX_KEY_SEQUENCE_STEPS];
		size_t length;
		struct wl_event_source *timer;
	} key_sequence;

	struct wl_listener new_input;

	struct wl_listener cursor_motion;
	struct wl_listener cursor_motion_absolute;
	struct wl_listener cursor_button;
	struct wl_listener cursor_axis;
	struct wl_listener cursor_frame;

	struct wl_listener request_set_cursor;
	struct wl_listener request_set_shape;
	struct wl_listener request_set_selection;
	struct wl_listener request_set_primary_selection;
};

bool sweets_drag_init(struct sweets_seat *seat);
void sweets_drag_finish(struct sweets_seat *seat);
void sweets_drag_icons_move(struct sweets_seat *seat, double x, double y);

struct sweets_keyboard {
	struct wl_list link; // sweets_seat.keyboards
	struct sweets_seat *seat;
	struct wlr_keyboard *wlr_keyboard;
	bool is_virtual;

	struct wl_listener modifiers;
	struct wl_listener key;
	struct wl_listener destroy;
};

struct sweets_pointer {
	struct wl_list link; // sweets_seat.pointers
	struct sweets_seat *seat;
	struct wlr_input_device *device;

	struct wl_listener destroy;
};

struct sweets_touch {
	struct wl_list link;
	struct sweets_seat *seat;
	struct wlr_input_device *device;

	struct wl_listener down;
	struct wl_listener up;
	struct wl_listener motion;
	struct wl_listener cancel;
	struct wl_listener frame;
	struct wl_listener destroy;
};

struct sweets_tablet {
	struct wl_list link;
	struct sweets_seat *seat;
	struct wlr_input_device *device;
	struct wlr_tablet_v2_tablet *tablet_v2;
	struct wl_list tools; // sweets_tablet_tool.link

	struct wl_listener axis;
	struct wl_listener proximity;
	struct wl_listener tip;
	struct wl_listener button;
	struct wl_listener destroy;
};

struct sweets_tablet_tool {
	struct wl_list link;
	struct sweets_tablet *tablet;
	struct wlr_tablet_tool *wlr_tool;
	struct wlr_tablet_v2_tablet_tool *tool_v2;
	double x;
	double y;
	bool positioned;

	struct wl_listener set_cursor;
	struct wl_listener destroy;
};

struct sweets_tablet_pad {
	struct wl_list link;
	struct sweets_seat *seat;
	struct sweets_tablet *tablet;
	struct wlr_input_device *device;
	struct wlr_tablet_pad *pad;
	struct wlr_tablet_v2_tablet_pad *pad_v2;
	struct wlr_surface *surface;

	struct wl_listener attach;
	struct wl_listener button;
	struct wl_listener ring;
	struct wl_listener strip;
	struct wl_listener surface_destroy;
	struct wl_listener destroy;
};

struct sweets_switch {
	struct wl_list link;
	struct sweets_seat *seat;
	struct wlr_input_device *device;

	struct wl_listener toggle;
	struct wl_listener destroy;
};

// Create the seat: wlr_seat, cursor, xcursor theme, and the new_input listener
struct sweets_seat *sweets_seat_create(struct sweets_compositor *compositor);

// Tear down the seat and all attached keyboards
void sweets_seat_destroy(struct sweets_seat *seat);

// Refresh the advertised seat capabilities from the current device set
void sweets_seat_update_capabilities(struct sweets_seat *seat);

// Give keyboard focus to a raw surface (override-redirect X11 menus, etc.)
// Pass NULL to clear focus. No-op while the session is locked
void sweets_seat_focus_surface(
	struct sweets_seat *seat, struct wlr_surface *surface);

// Cursor wiring, implemented in input/seat/cursor.c
bool sweets_cursor_init(struct sweets_seat *seat);
void sweets_cursor_finish(struct sweets_seat *seat);
// Re-send pointer enter/motion to the surface under the cursor (no warp)
void sweets_cursor_refresh_focus(struct sweets_seat *seat);
// Cancel a pending debounced default cursor (a client claimed the cursor)
void sweets_cursor_cancel_pending_default(struct sweets_seat *seat);
void sweets_cursor_apply_config(struct sweets_compositor *compositor);
void sweets_cursor_warp_to_output_center(
	struct sweets_seat *seat, struct sweets_output *output);
void sweets_cursor_warp_to_view_center(
	struct sweets_seat *seat, struct sweets_view *view);
void sweets_cursor_warp_to_view_visible_center(
	struct sweets_seat *seat, struct sweets_view *view);
// Capture the pointer offset within a view; false if the pointer is off it
bool sweets_cursor_view_offset(struct sweets_seat *seat,
	struct sweets_view *view, double *dx, double *dy);
// Restore the pointer to a saved offset within a view
void sweets_cursor_warp_to_view_offset(struct sweets_seat *seat,
	struct sweets_view *view, double dx, double dy);
// Capture the pointer position within a view as a fraction of its size
bool sweets_cursor_view_fraction(struct sweets_seat *seat,
	struct sweets_view *view, double *fx, double *fy);
// Warp the pointer to a fractional position within a view
void sweets_cursor_warp_to_view_fraction(struct sweets_seat *seat,
	struct sweets_view *view, double fx, double fy);

// Adopt a new keyboard device, implemented in input/keyboard/keyboard.c
void sweets_keyboard_create(
	struct sweets_seat *seat, struct wlr_input_device *device);
void sweets_keyboard_destroy(struct sweets_keyboard *keyboard);

// Key-sequence state is owned by the seat and shared by all keyboards
bool sweets_keybindings_init(struct sweets_seat *seat);
void sweets_keybindings_finish(struct sweets_seat *seat);
void sweets_keybindings_reset(struct sweets_compositor *compositor);

void sweets_touch_create(
	struct sweets_seat *seat, struct wlr_input_device *device);
void sweets_touch_destroy(struct sweets_touch *touch);
void sweets_tablet_create(
	struct sweets_seat *seat, struct wlr_input_device *device);
void sweets_tablet_destroy(struct sweets_tablet *tablet);
struct sweets_tablet_tool *sweets_tablet_tool_get(
	struct sweets_tablet *tablet, struct wlr_tablet_tool *wlr_tool);
void sweets_tablet_tools_destroy(struct sweets_tablet *tablet);
bool sweets_tablet_tool_motion(struct sweets_tablet_tool *tool,
	struct wlr_surface *surface, double sx, double sy,
	struct sweets_view *view);
bool sweets_tablet_tool_v2_active(struct sweets_tablet_tool *tool);
void sweets_tablet_tool_proximity_out(struct sweets_tablet_tool *tool);
void sweets_tablet_tool_notify_axes(struct sweets_tablet_tool *tool,
	const struct wlr_tablet_tool_axis_event *event);
void sweets_tablet_tool_notify_tip(struct sweets_tablet_tool *tool, bool down);
void sweets_tablet_tool_notify_button(
	struct sweets_tablet_tool *tool, uint32_t button, bool pressed);
void sweets_tablet_pad_create(
	struct sweets_seat *seat, struct wlr_input_device *device);
void sweets_tablet_pad_destroy(struct sweets_tablet_pad *pad);
void sweets_tablet_pads_attach_tablet(struct sweets_tablet *tablet);
void sweets_tablet_pads_detach_tablet(struct sweets_tablet *tablet);
void sweets_tablet_pads_set_surface(
	struct sweets_tablet *tablet, struct wlr_surface *surface);
void sweets_switch_create(
	struct sweets_seat *seat, struct wlr_input_device *device);
void sweets_switch_destroy(struct sweets_switch *input_switch);

void sweets_keyboard_apply_config(struct sweets_compositor *compositor);

void sweets_libinput_apply_config(struct sweets_compositor *compositor);

#endif
