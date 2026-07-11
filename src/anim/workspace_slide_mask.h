#ifndef SWEETS_WORKSPACE_SLIDE_MASK_H
#define SWEETS_WORKSPACE_SLIDE_MASK_H

struct sweets_output;

// Exclude slides owned by other outputs while this output builds its frame
void sweets_ws_slide_mask_begin(struct sweets_output *render_output);

void sweets_ws_slide_mask_end(struct sweets_output *render_output);

#endif
