#ifndef SWEETS_CAPTURE_TOPLEVEL_CAPTURE_H
#define SWEETS_CAPTURE_TOPLEVEL_CAPTURE_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_view;

bool sweets_toplevel_capture_init(struct sweets_compositor *compositor);

void sweets_view_capture_finish(struct sweets_view *view);

#endif
