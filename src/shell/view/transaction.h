#ifndef SWEETS_TRANSACTION_H
#define SWEETS_TRANSACTION_H

#include <stdbool.h>

struct sweets_view;

bool sweets_transaction_defer_first_reveal(struct sweets_view *view);
void sweets_transaction_apply_pending(struct sweets_view *view);
// Clip staged siblings into their future slots in the same frame `revealing`
// appears, so a transparent window never overlaps a not-yet-resized sibling
void sweets_transaction_apply_staged_layout(struct sweets_view *revealing);
void sweets_transaction_cancel(struct sweets_view *view);
void sweets_transaction_destroy(struct sweets_view *view);

#endif
