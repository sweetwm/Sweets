#ifndef SWEETS_ANIM_OUTPUT_MASK_H
#define SWEETS_ANIM_OUTPUT_MASK_H

struct sweets_output;

// Exclude animations owned by other outputs while building this output
void sweets_anim_output_mask_begin(struct sweets_output *render_output);

void sweets_anim_output_mask_end(struct sweets_output *render_output);

#endif
