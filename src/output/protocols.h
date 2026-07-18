#ifndef SWEETS_OUTPUT_PROTOCOLS_H
#define SWEETS_OUTPUT_PROTOCOLS_H

#include <stdbool.h>

struct sweets_compositor;

// --- gamma control ---

bool sweets_output_gamma_init(struct sweets_compositor *compositor);
void sweets_output_gamma_finish(struct sweets_compositor *compositor);

// --- output power ---

bool sweets_output_power_init(struct sweets_compositor *compositor);
void sweets_output_power_finish(struct sweets_compositor *compositor);

// --- tearing control ---

bool sweets_tearing_init(struct sweets_compositor *compositor);

#endif
