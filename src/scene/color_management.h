#ifndef SWEETS_SCENE_COLOR_MANAGEMENT_H
#define SWEETS_SCENE_COLOR_MANAGEMENT_H

#include <stdbool.h>

struct sweets_compositor;

// color-management-v1 + color-representation-v1
bool sweets_color_management_init(struct sweets_compositor *compositor);

#endif
