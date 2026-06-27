#ifndef SWEETS_TRANSACTION_ENGINE_H
#define SWEETS_TRANSACTION_ENGINE_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_view;

// The atomic layout transaction. Operations stage each tiled view's target slot
// and then commit once; the engine freezes every view that must resize at its
// current frame, configures the new sizes, and applies all slots in one frame
// once the clients have caught up (or a timeout fires). Holding the old frames
// until everyone is ready is what keeps relayouts flash-free regardless of
// client speed

// Stage a view's target slot (top-left x,y and content w,h). Lazily opens the
// transaction; a revealed view already in its slot is skipped
void sweets_txn_stage(struct sweets_view *view, int x, int y, int w, int h);

// Configure the staged views that must resize, freeze their frames, and either
// apply immediately (nothing to wait on) or wait for client buffers
void sweets_txn_commit(struct sweets_compositor *compositor);

// A client committed a buffer; advance the transaction. Returns true if the
// view belongs to the active transaction, so the caller skips its own fallback
bool sweets_txn_notify_ready(struct sweets_view *view);

// Drop a view from the transaction (unmap, minimize, destroy)
void sweets_txn_forget_view(struct sweets_view *view);

// Tear down the transaction and its timer on shutdown
void sweets_txn_destroy(struct sweets_compositor *compositor);

#endif
