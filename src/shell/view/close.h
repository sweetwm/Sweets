#ifndef SWEETS_CLOSE_H
#define SWEETS_CLOSE_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_view;
struct sweets_workspace;
struct sweets_output;

// fade animates the detached snapshot out; holds pass false and stay static
void sweets_close_snapshot_detach(struct sweets_view *view,
	struct sweets_workspace *workspace, bool fade);
void sweets_view_prepare_close_snapshot(struct sweets_view *view);
void sweets_view_snapshot_vacated_slot(struct sweets_view *view,
	struct sweets_workspace *workspace, bool fade);
void sweets_close_snapshots_maybe_finish(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace);
void sweets_close_snapshots_supersede(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace);
bool sweets_close_snapshots_active(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace);
bool sweets_close_snapshots_block_occlusion(
	struct sweets_compositor *compositor,
	struct sweets_workspace *workspace);

// Returns true while a close fade still wants frames
bool sweets_close_snapshots_tick(struct sweets_output *output);
void sweets_close_snapshots_destroy_all(struct sweets_compositor *compositor);

#endif
