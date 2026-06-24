#ifndef SWEETS_WORKSPACE_SPECIAL_H
#define SWEETS_WORKSPACE_SPECIAL_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_output;
struct sweets_view;
struct sweets_workspace;
struct wlr_surface;

bool sweets_special_workspace_init(struct sweets_compositor *compositor);
void sweets_special_workspace_finish(struct sweets_compositor *compositor);

bool sweets_special_workspace_visible(
	const struct sweets_compositor *compositor);
bool sweets_special_workspace_contains(const struct sweets_view *view);
struct sweets_workspace *sweets_special_workspace(
	struct sweets_compositor *compositor);

void sweets_special_workspace_toggle(struct sweets_compositor *compositor);
void sweets_special_workspace_move_focused(
	struct sweets_compositor *compositor);
void sweets_special_workspace_assign_view(struct sweets_view *view);
void sweets_special_workspace_arrange(struct sweets_compositor *compositor);
void sweets_special_workspace_update(struct sweets_compositor *compositor);
void sweets_special_workspace_output_destroyed(
	struct sweets_compositor *compositor, struct sweets_output *output);
void sweets_special_workspace_view_unmapped(
	struct sweets_compositor *compositor,
	struct sweets_workspace *workspace);

struct sweets_view *sweets_special_workspace_view_from_surface(
	struct sweets_compositor *compositor, struct wlr_surface *surface);
struct sweets_view *sweets_special_workspace_cycle_focus(
	struct sweets_compositor *compositor, int dir);

#endif
