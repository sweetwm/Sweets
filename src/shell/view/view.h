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
	int slide_base_x, slide_base_y; // workspace-slide origin (transient)
	int slide_content_w, slide_content_h; // content size captured for the
					      // slide clip (transient)
	bool slide_off; // slide hid this view past the output edge (transient)
	bool slide_animating; // view is mid workspace-slide; its scene position
			      // is a transient offset, not its resting slot
	bool anim_output_masked; // hidden while another output builds its frame

	bool open_anim_active; // open/layout reveal in progress (transient)
	bool open_anim_layout_reveal; // uncovering an occluded layout member
	struct timespec open_anim_start;
	struct wlr_scene_tree *open_zoom_snapshot; // owned transient visual
	struct wlr_box open_zoom_source_box;
	float open_zoom_initial_scale;

	bool move_anim_active;
	bool move_uses_saved_buffer;
	bool move_scales_saved_buffer;
	bool move_anim_target_occluded;
	bool move_anim_partition_fill; // hidden stack row follows winner split
	bool move_anim_partition_horizontal;
	bool move_anim_partition_reverse;   // hidden monocle row contracts
	bool move_anim_partition_underlay;  // final tile below reverse movers
	bool move_anim_stationary_underlay; // fixed slot below winner
	bool mode_cover_member; // frozen below an entering maximized view
	bool mode_cover_snapshot_member; // included in the frozen frame
	struct timespec move_anim_start;
	double move_anim_duration_ms;
	int move_from_x, move_from_y, move_from_w, move_from_h; // start box
	int move_to_x, move_to_y, move_to_w, move_to_h;		// target box
	int move_cur_x, move_cur_y, move_cur_w, move_cur_h; // last applied box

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
	// Layout transaction membership (see transaction_engine.c)
	struct wl_list txn_link; // sweets_compositor.txn_views
	bool txn_member;	 // in the transaction (this or a queued round)
	bool txn_in_round;   // participating in the round currently in flight
	bool txn_configured; // configure already sent for the round target
	bool txn_ready;	     // round target satisfied (buffer landed/no resize)
	bool txn_late_reveal; // timeout holds snapshot until target commit
	bool txn_interactive_resize; // round originated from pointer resize
	struct sweets_txn_animation txn_animation;
	bool txn_reveal_handoff; // was an occluded hold, now uncovering into a
				 // visible slot: reveal behind movers, no glide
	uint32_t txn_serial;	 // serial of the staged configure
	// Target queued while a round is in flight (continuous pointer resize)
	bool txn_next_dirty;
	int txn_next_x, txn_next_y, txn_next_w, txn_next_h;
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
	// Bounds a timed-out snapshot hold so input always returns to live
	// content
	struct wl_event_source *txn_late_reveal_timer;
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
