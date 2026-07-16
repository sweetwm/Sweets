#ifndef SWEETS_LATE_REVEAL_H
#define SWEETS_LATE_REVEAL_H

#include <stdbool.h>

struct sweets_view;
struct sweets_compositor;

void sweets_txn_prepare_first_reveals(struct sweets_compositor *compositor);
bool sweets_txn_late_reveal_begin(struct sweets_view *view);
void sweets_txn_late_reveal_finish(struct sweets_view *view);
void sweets_txn_late_reveal_cancel(struct sweets_view *view);
void sweets_txn_late_reveal_forget(struct sweets_view *view);

#endif
