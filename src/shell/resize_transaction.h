#ifndef SWEETS_RESIZE_TRANSACTION_H
#define SWEETS_RESIZE_TRANSACTION_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_view;
struct sweets_workspace;

// Start/finish the XDG resize state for a pointer resize.
bool sweets_resize_transaction_begin(struct sweets_view *view);
void sweets_resize_transaction_end(struct sweets_view *view);

// Queue the latest tiled slot, then send one coalesced configure round.
void sweets_resize_transaction_stage(
	struct sweets_view *view, int x, int y, int content_w, int content_h);
void sweets_resize_transaction_commit(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace);

// Consume commits that belong to the current tiled resize round.
bool sweets_resize_transaction_handle_commit(struct sweets_view *view);

// Abort retained resize state before workspace/output/view teardown.
void sweets_resize_transaction_cancel(struct sweets_compositor *compositor);
void sweets_resize_transaction_destroy(struct sweets_compositor *compositor);

#endif
