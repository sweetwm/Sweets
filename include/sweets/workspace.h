#ifndef SWEETS_WORKSPACE_H
#define SWEETS_WORKSPACE_H

#include <wayland-server-core.h>

#define SWEETS_WORKSPACE_COUNT 9

struct sweets_server;
struct sweets_output;
struct sweets_view;

struct sweets_workspace {
	struct sweets_output *output;
	struct wl_list views; // sweets_view.link
};

// Initialize an output's workspaces (all empty) and make the first one active
void sweets_workspace_init(struct sweets_output *output);

// The output the user is currently acting on: the one under the cursor, else
// the first output. NULL when no outputs exist
struct sweets_output *sweets_output_current(struct sweets_server *server);

// Place a freshly mapped view on the current output's active workspace
void sweets_view_assign_workspace(
	struct sweets_server *server, struct sweets_view *view);

// Show workspace `index` on `output`, hiding the previously active one and
// moving focus onto the newly shown workspace
void sweets_workspace_switch(
	struct sweets_server *server, struct sweets_output *output, int index);

// Move `view` to workspace `index` on its own output
void sweets_workspace_move_view(
	struct sweets_server *server, struct sweets_view *view, int index);

#endif
