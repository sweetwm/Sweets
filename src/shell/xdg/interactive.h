#ifndef SWEETS_SHELL_XDG_INTERACTIVE_H
#define SWEETS_SHELL_XDG_INTERACTIVE_H

#include <stdbool.h>
#include <stdint.h>

struct wlr_seat;
struct wlr_seat_client;
struct wlr_surface;

bool sweets_xdg_interactive_request_valid(struct wlr_seat *seat,
	struct wlr_seat_client *request_seat,
	struct wlr_surface *toplevel_surface, uint32_t serial);
bool sweets_xdg_resize_edges_valid(uint32_t edges);

#endif
