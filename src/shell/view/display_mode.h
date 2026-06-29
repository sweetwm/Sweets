#ifndef SWEETS_DISPLAY_MODE_H
#define SWEETS_DISPLAY_MODE_H

#include <stdbool.h>

#include "shell/view/view.h"

void sweets_view_set_mode(struct sweets_view *view, enum sweets_view_mode mode);
void sweets_view_set_fullscreen(struct sweets_view *view, bool fullscreen);
void sweets_view_toggle_fullscreen(struct sweets_view *view);
void sweets_view_toggle_maximize(struct sweets_view *view);

struct sweets_view *sweets_view_workspace_admit(
	struct sweets_workspace *target, struct sweets_view *incoming);

#endif
