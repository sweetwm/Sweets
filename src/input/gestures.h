#ifndef SWEETS_GESTURES_H
#define SWEETS_GESTURES_H

#include <stdbool.h>

struct sweets_seat;

bool sweets_gestures_init(struct sweets_seat *seat);
void sweets_gestures_finish(struct sweets_seat *seat);

#endif
