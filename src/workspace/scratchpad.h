#ifndef SWEETS_WORKSPACE_SCRATCHPAD_H
#define SWEETS_WORKSPACE_SCRATCHPAD_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_output;
struct sweets_view;
struct wlr_surface;

// Create the scratchpad scene layer and state
bool sweets_scratchpad_init(struct sweets_compositor *compositor);

// Release scratchpad state before the compositor scene is destroyed
void sweets_scratchpad_finish(struct sweets_compositor *compositor);

// Move the focused view into the shared scratchpad workspace
void sweets_scratchpad_move_focused(struct sweets_compositor *compositor);

// Attach a newly mapped view while the scratchpad is visible
void sweets_scratchpad_place_view(struct sweets_view *view);

// Show or hide the complete scratchpad workspace
void sweets_scratchpad_toggle(struct sweets_compositor *compositor);

// Reflow the scratchpad tiles when it is visible
void sweets_scratchpad_arrange(struct sweets_compositor *compositor);

// Resize the dim overlay after output layout changes
void sweets_scratchpad_update(struct sweets_compositor *compositor);

// Rehome or hide the scratchpad when its output disappears
void sweets_scratchpad_output_destroyed(
	struct sweets_compositor *compositor, struct sweets_output *output);

bool sweets_scratchpad_visible(const struct sweets_compositor *compositor);
bool sweets_scratchpad_contains(const struct sweets_view *view);
bool sweets_scratchpad_has_pending_layout(
	const struct sweets_compositor *compositor);
struct sweets_output *sweets_scratchpad_output(
	struct sweets_compositor *compositor);
struct sweets_view *sweets_scratchpad_view_from_surface(
	struct sweets_compositor *compositor, struct wlr_surface *surface);
struct sweets_view *sweets_scratchpad_cycle_focus(
	struct sweets_compositor *compositor, int dir);

// Reflow and restore focus after a scratchpad view unmaps
void sweets_scratchpad_view_unmapped(struct sweets_compositor *compositor);

#endif
