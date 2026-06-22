#ifndef SWEETS_RESIZE_TRANSACTION_INTERNAL_H
#define SWEETS_RESIZE_TRANSACTION_INTERNAL_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_workspace;

void sweets_resize_set_workspace_resizing(
	struct sweets_workspace *workspace, bool resizing);
bool sweets_resize_has_queued_targets(struct sweets_workspace *workspace);
void sweets_resize_restore_live_views(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace);

#endif
