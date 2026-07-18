#include "shell/xdg/interactive.h"

#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/util/edges.h>

bool sweets_xdg_interactive_request_valid(struct wlr_seat *seat,
	struct wlr_seat_client *request_seat,
	struct wlr_surface *toplevel_surface, uint32_t serial) {
	if (seat == NULL || request_seat == NULL || toplevel_surface == NULL ||
		request_seat->seat != seat ||
		seat->pointer_state.focused_client != request_seat) {
		return false;
	}

	struct wlr_surface *focused = seat->pointer_state.focused_surface;
	if (focused == NULL ||
		wlr_surface_get_root_surface(focused) != toplevel_surface) {
		return false;
	}

	return wlr_seat_validate_pointer_grab_serial(seat, NULL, serial);
}

bool sweets_xdg_resize_edges_valid(uint32_t edges) {
	switch (edges) {
	case WLR_EDGE_TOP:
	case WLR_EDGE_BOTTOM:
	case WLR_EDGE_LEFT:
	case WLR_EDGE_RIGHT:
	case WLR_EDGE_TOP | WLR_EDGE_LEFT:
	case WLR_EDGE_TOP | WLR_EDGE_RIGHT:
	case WLR_EDGE_BOTTOM | WLR_EDGE_LEFT:
	case WLR_EDGE_BOTTOM | WLR_EDGE_RIGHT:
		return true;
	default:
		return false;
	}
}
