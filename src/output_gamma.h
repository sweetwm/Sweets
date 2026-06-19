#ifndef SWEETS_OUTPUT_GAMMA_H
#define SWEETS_OUTPUT_GAMMA_H

#include <stdbool.h>

struct sweets_compositor;

bool sweets_output_gamma_init(struct sweets_compositor *compositor);
void sweets_output_gamma_finish(struct sweets_compositor *compositor);

#endif
