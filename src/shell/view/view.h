#ifndef SWEETS_VIEW_H
#define SWEETS_VIEW_H

#include <stdbool.h>
#include <stdint.h>
#include <time.h>
#include <wayland-server-core.h>
#include <wlr/util/box.h>

#include "config/config.h" // enum sweets_window_anchor
#include "shell/view/transaction_animation.h"

struct sweets_compositor;
struct sweets_workspace;
struct sweets_view;
struct sweets_group;
struct wlr_surface;
struct wlr_xdg_toplevel;
struct wlr_foreign_toplevel_handle_v1;
struct wlr_ext_foreign_toplevel_handle_v1;
struct wlr_scene;
struct wlr_scene_tree;
struct wlr_scene_rect;
struct wlr_ext_image_capture_source_v1;

// How a view is displayed; the three modes are mutually exclusive
enum sweets_view_mode {
	SWEETS_VIEW_NORMAL,	// tiled or floating per `floating`
	SWEETS_VIEW_FULLSCREEN, // whole output, no gaps or borders, above
				// layers
	SWEETS_VIEW_MAXIMIZED,	// usable area minus outer gaps, keeps borders
};

// Which shell backs a view; selects the configure/reveal path
enum sweets_view_type {
	SWEETS_VIEW_XDG,
	SWEETS_VIEW_XWAYLAND,
};

enum sweets_focus_intent {
	SWEETS_FOCUS_NEVER,    // No Input model: never accepts keyboard focus
	SWEETS_FOCUS_UNLIKELY, // Globally Active, not a normal/dialog window
	SWEETS_FOCUS_LIKELY,   // Globally Active normal/dialog window
	SWEETS_FOCUS_ALWAYS,   // Passive/Local model, or any non-X11 client
};

// Workspace-slide participation; all transient (see anim/workspace/slide.c)
struct sweets_view_slide {
	int base_x, base_y;	  // workspace-slide origin
	int content_w, content_h; // content size captured for the slide clip
	bool off;		  // slide hid this view past the output edge
	bool animating; // mid workspace-slide; scene position is a transient
			// offset, not its resting slot
};

// Open/layout-reveal animation state (see anim/view/open.c)
struct sweets_view_open_anim {
	bool active;	    // open/layout reveal in progress (transient)
	bool layout_reveal; // uncovering an occluded layout member
	struct timespec start;
	struct wlr_scene_tree *zoom_snapshot; // owned transient visual
	struct wlr_box zoom_source_box;
	float zoom_initial_scale;
};

// Move/resize glide animation state (see anim/view/move.c)
struct sweets_view_move_anim {
	bool active;
	bool uses_saved_buffer;
	bool scales_saved_buffer;
	bool target_occluded;
	bool partition_fill; // hidden stack row follows winner split
	bool partition_horizontal;
	bool partition_reverse;	  // hidden monocle row contracts
	bool partition_underlay;  // final tile below reverse movers
	bool stationary_underlay; // fixed slot below winner
	struct timespec start;
	double duration_ms;
	int from_x, from_y, from_w, from_h; // start box
	int to_x, to_y, to_w, to_h;	    // target box
	int cur_x, cur_y, cur_w, cur_h;	    // last applied box
};

// Maximize/fullscreen cover membership (see anim/view/mode_cover.c)
struct sweets_view_mode_cover {
	bool member;	      // frozen below an entering maximized view
	bool snapshot_member; // included in the frozen frame
};

// Layout transaction membership (see transaction_engine.c)
struct sweets_view_txn {
	struct wl_list link; // sweets_compositor.txn_views
	bool member;	     // in the transaction (this or a queued round)
	bool in_round;	     // participating in the round currently in flight
	bool configured;     // configure already sent for the round target
	bool ready;	     // round target satisfied (buffer landed/no resize)
	bool late_reveal;    // timeout holds snapshot until target commit
	bool interactive_resize; // round originated from pointer resize
	struct sweets_txn_animation animation;
	bool reveal_handoff; // was an occluded hold, now uncovering into a
			     // visible slot: reveal behind movers, no glide
	uint32_t serial;     // serial of the staged configure
	// Target queued while a round is in flight (continuous pointer resize)
	bool next_dirty;
	int next_x, next_y, next_w, next_h;
	// Bounds a timed-out snapshot hold so input always returns to live
	// content
	struct wl_event_source *late_reveal_timer;
};

struct sweets_view_impl {
	void (*get_geometry)(struct sweets_view *view, struct wlr_box *geo);
	const char *(*get_app_id)(struct sweets_view *view);
	const char *(*get_title)(struct sweets_view *view);
	void (*set_activated)(struct sweets_view *view, bool activated);
	void (*set_fullscreen)(struct sweets_view *view, bool fullscreen);
	void (*set_tiled)(struct sweets_view *view, uint32_t edges);
	uint32_t (*configure)(struct sweets_view *view, struct wlr_box box);
	void (*close)(struct sweets_view *view);
	// Optional: keyboard-focus willingness. NULL means SWEETS_FOCUS_ALWAYS
	enum sweets_focus_intent (*focus_intent)(struct sweets_view *view);
};

struct sweets_view {
	struct wl_list link; // sweets_workspace.views
	struct sweets_compositor *compositor;
	struct sweets_workspace *workspace;
	const struct sweets_view_impl *impl;
	enum sweets_view_type type;
	struct wlr_surface *surface; // backing toplevel surface
	struct wlr_xdg_toplevel *xdg_toplevel;
	struct wlr_foreign_toplevel_handle_v1 *foreign_toplevel;
	struct wlr_ext_foreign_toplevel_handle_v1 *ext_foreign_toplevel;

	// Scene layout
	struct wlr_scene_tree *scene_tree;
	struct wlr_scene_tree *surface_tree;
	struct wlr_scene_tree *close_snapshot;
	struct wlr_scene_tree
		*saved_buffer; // frozen content during a transaction
	int saved_buffer_x, saved_buffer_y; // captured content origin
	int saved_buffer_surface_x, saved_buffer_surface_y;
	struct wlr_box saved_buffer_scale_source;
	struct wlr_scene_rect *border[4];
#ifdef SWEETS_RADIUS_SPIKE
	struct wlr_scene_rect *rounded_border;
#endif
	float border_opacity; // whole-window fade multiplier for borders (1.0)

	// Per-window capture
	struct wlr_scene *capture_scene;
	struct wlr_ext_image_capture_source_v1 *capture_source;
	struct wl_listener capture_source_destroy;

	bool floating; // skipped by the tiler; positioned freely
	enum sweets_window_anchor anchor; // floating placement; CENTER default
	bool has_coords; // floating placement uses coords, not the anchor
	double coords_x, coords_y;  // top-left; > 1 px, 0 <= v <= 1 fraction
	enum sweets_view_mode mode; // normal, fullscreen, or maximized
	bool mode_by_client; // fullscreen/maximize came from the client/rule,
			     // not the user toggle; protects games/video
	int saved_x, saved_y, saved_w,
		saved_h;     // floating geometry to restore
			     // when leaving fullscreen/maximize
	double stack_weight; // relative height share in the stack (default 1.0)
	double grid_weight;  // relative width share in its grid row
			     // (default 1.0)
	struct sweets_group *group; // non-NULL: member of a tabbed group
	int tile_w, tile_h; // content size the tiler assigned; caps the border
	uint32_t focus_stamp; // focus_clock at last focus for MRU navigation
	struct sweets_view_slide slide;
	bool anim_output_masked; // hidden while another output builds its frame

	struct sweets_view_open_anim open_anim;
	struct sweets_view_move_anim move_anim;
	struct sweets_view_mode_cover mode_cover;

	struct sweets_workspace *restore_ws;
	struct sweets_view *restore_prev;

	bool cursor_saved;
	double cursor_dx;
	double cursor_dy;

	bool revealed; // scene node shown (after first paint covering the slot)
	bool minimized; // hidden from layout and focus; restorable via taskbar
	bool vacating_cover; // leaving fullscreen/maximize; still covers until
			     // it shrinks back, so keep occluding siblings
			     // meanwhile
	bool urgent; // client is demanding attention (drawn with urgent border)
	bool undecorated; // client asked for no server border (X11 _MOTIF
			  // hints)
	bool close_requested;
	char *icon_name;    // xdg-toplevel-icon themed name override, or NULL
	bool pending_dirty; // configured for a new size, awaiting the buffer
	int pending_x, pending_y, pending_w, pending_h; // target slot/content
	struct sweets_view_txn txn;
	struct sweets_workspace *depart_ws;
	uint32_t commit_count;
	struct timespec created_at;

	struct wl_listener map;
	struct wl_listener unmap;
	struct wl_listener commit;
	struct wl_listener destroy;
	struct wl_listener new_popup;
	struct wl_listener request_move;
	struct wl_listener request_resize;
	struct wl_listener request_fullscreen;
	struct wl_listener foreign_request_activate;
	struct wl_listener foreign_request_maximize;
	struct wl_listener foreign_request_minimize;
	struct wl_listener foreign_request_fullscreen;
	struct wl_listener foreign_request_close;
	struct wl_listener foreign_destroy;
	struct wl_listener foreign_set_title;
	struct wl_listener foreign_set_app_id;
	struct wl_listener ext_foreign_destroy;
	struct wl_event_source *close_snapshot_timer;
};

struct wlr_box sweets_view_geometry(struct sweets_view *view);
const char *sweets_view_app_id(struct sweets_view *view);
const char *sweets_view_title(struct sweets_view *view);
void sweets_view_set_activated(struct sweets_view *view, bool activated);
void sweets_view_notify_fullscreen(struct sweets_view *view, bool fullscreen);
void sweets_view_set_tiled(struct sweets_view *view, uint32_t edges);
uint32_t sweets_view_configure(struct sweets_view *view, struct wlr_box box);
void sweets_view_send_close(struct sweets_view *view);

bool sweets_view_send_frame_done(struct sweets_view *view);

// Keyboard-focus willingness; defaults to SWEETS_FOCUS_ALWAYS
enum sweets_focus_intent sweets_view_focus_intent(struct sweets_view *view);

bool sweets_view_accepts_auto_focus(struct sweets_view *view);

void sweets_view_set_urgent(struct sweets_view *view, bool urgent);

void sweets_view_map_common(struct sweets_view *view);
void sweets_view_unmap_common(struct sweets_view *view);

void sweets_view_place_mapped(struct sweets_view *view);

void sweets_view_focus(struct sweets_view *view);

void sweets_view_sync_focus_borders(struct sweets_workspace *workspace);

// Keyboard focus
void sweets_view_focus_active(struct sweets_compositor *compositor);

struct sweets_view *sweets_view_at(struct sweets_compositor *compositor,
	double lx, double ly, struct wlr_surface **surface, double *sx,
	double *sy);

struct sweets_view *sweets_view_from_surface(
	struct sweets_compositor *compositor, struct wlr_surface *surface);

// The view that currently holds keyboard focus, or NULL
struct sweets_view *sweets_view_focused(struct sweets_compositor *compositor);

void sweets_view_clear_keyboard_focus(struct sweets_compositor *compositor);

bool sweets_view_request_activate(struct sweets_view *view);

struct sweets_view *sweets_view_workspace_mru(
	struct sweets_workspace *workspace, struct sweets_view *except);

struct sweets_view *sweets_view_workspace_exclusive(
	struct sweets_workspace *workspace, struct sweets_view *except);

struct sweets_view *sweets_view_cycle_focus(
	struct sweets_compositor *compositor, int dir);

// Ask the view's client to close
void sweets_view_close(struct sweets_view *view);

#endif
