#ifndef SWEETS_TEARING_H
#define SWEETS_TEARING_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_output;

bool sweets_tearing_init(struct sweets_compositor *compositor);

bool sweets_output_wants_tearing(struct sweets_output *output);

#endif
