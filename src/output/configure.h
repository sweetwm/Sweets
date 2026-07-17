#ifndef SWEETS_OUTPUT_CONFIGURE_H
#define SWEETS_OUTPUT_CONFIGURE_H

#include <stdbool.h>

struct sweets_compositor;
struct wlr_output;
struct wlr_output_layout_output;

bool sweets_output_commit_configured_state(
	struct sweets_compositor *compositor, struct wlr_output *wlr_output);
bool sweets_output_disable_unmanaged(struct wlr_output *wlr_output);
struct wlr_output_layout_output *sweets_output_place(
	struct sweets_compositor *compositor, struct wlr_output *wlr_output);

#endif
