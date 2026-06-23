#ifndef SWEETS_WORKSPACE_H
#define SWEETS_WORKSPACE_H

#include <stdbool.h>
#include <wayland-server-core.h>

// Workspaces 1..10, bound to MOD+1..9 and MOD+0
#define SWEETS_WORKSPACE_COUNT 10

struct sweets_compositor;
struct sweets_output;
struct sweets_view;
struct wlr_ext_workspace_handle_v1;

struct sweets_workspace {
	struct sweets_output *output;
	struct wlr_ext_workspace_handle_v1 *ext_workspace;
	int index;
	struct wl_list views; // sweets_view.link
	// Pointer position to restore on return, relative to the focused view
	// origin
	bool cursor_saved;
	double cursor_dx;
	double cursor_dy;
};

// Initialize an output's workspaces (all empty) and make the first one active
void sweets_workspace_init(struct sweets_output *output);

// Re-apply configured workspace owners after reload or output hotplug
void sweets_workspace_apply_config(struct sweets_compositor *compositor);

// Logical active output for keyboard-driven actions
struct sweets_output *sweets_output_current(
	struct sweets_compositor *compositor);

// Mark an output as active for keyboard-driven actions
void sweets_output_activate(
	struct sweets_compositor *compositor, struct sweets_output *output);

// Real pointer input makes the output under the cursor active
void sweets_output_activate_at_cursor(struct sweets_compositor *compositor);

// Place a freshly mapped view on the current output's active workspace
void sweets_view_assign_workspace(
	struct sweets_compositor *compositor, struct sweets_view *view);
void sweets_view_assign_workspace_on(struct sweets_compositor *compositor,
	struct sweets_view *view, struct sweets_output *output, int index);

// Show workspace `index` on `output`, hiding the previous one and moving focus
void sweets_workspace_switch(struct sweets_compositor *compositor,
	struct sweets_output *output, int index);

// Move `view` to workspace `index` on its own output
void sweets_workspace_move_view(struct sweets_compositor *compositor,
	struct sweets_view *view, int index);

#endif
