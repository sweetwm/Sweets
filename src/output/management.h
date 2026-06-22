#ifndef SWEETS_OUTPUT_MANAGEMENT_H
#define SWEETS_OUTPUT_MANAGEMENT_H

#include <stdbool.h>

struct sweets_compositor;

bool sweets_output_management_init(struct sweets_compositor *compositor);
void sweets_output_management_finish(struct sweets_compositor *compositor);
void sweets_output_management_publish(struct sweets_compositor *compositor);

#endif
