#ifndef SWEETS_OCCLUSION_H
#define SWEETS_OCCLUSION_H

#include <stdbool.h>

struct sweets_workspace;
struct sweets_view;

void sweets_layout_apply_occlusion(struct sweets_workspace *workspace);

// Apply occlusion to a non-active workspace (workspace-slide animation)
void sweets_layout_apply_occlusion_forced(struct sweets_workspace *workspace);

bool sweets_layout_relayout_inflight(struct sweets_workspace *workspace);

bool sweets_layout_view_target_occluded(struct sweets_view *view);

void sweets_layout_defer_departure(
	struct sweets_view *view, struct sweets_workspace *source);

#endif
