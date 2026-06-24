#include "nag.h"
#include "wlr-layer-shell-unstable-v1-client-protocol.h"

static void layer_configure(void *data, struct zwlr_layer_surface_v1 *surface,
	uint32_t serial, uint32_t width, uint32_t height) {
	struct sweets_nag *nag = data;
	zwlr_layer_surface_v1_ack_configure(surface, serial);
	nag->width = (int)width;
	nag->configured = true;

	// Height depends on wrapped text at the configured width; request the
	// fitted height first, then paint once the compositor confirms it
	int desired = sweets_nag_content_height(nag, nag->width);
	if ((int)height != desired) {
		nag->height = desired;
		zwlr_layer_surface_v1_set_size(surface, 0, (uint32_t)desired);
		wl_surface_commit(nag->surface);
		return;
	}
	nag->height = (int)height;
	sweets_nag_render(nag);
}

static void layer_closed(void *data, struct zwlr_layer_surface_v1 *surface) {
	struct sweets_nag *nag = data;
	nag->running = false;
}

static const struct zwlr_layer_surface_v1_listener layer_listener = {
	.configure = layer_configure,
	.closed = layer_closed,
};

static void surface_enter(
	void *data, struct wl_surface *surface, struct wl_output *output) {
}
static void surface_leave(
	void *data, struct wl_surface *surface, struct wl_output *output) {
}
static void surface_preferred_transform(
	void *data, struct wl_surface *surface, uint32_t transform) {
}

// Re-render at the compositor's preferred scale so text stays crisp on HiDPI
static void surface_preferred_scale(
	void *data, struct wl_surface *surface, int32_t factor) {
	struct sweets_nag *nag = data;
	if (factor < 1) {
		factor = 1;
	}
	if (factor == nag->scale) {
		return;
	}
	nag->scale = factor;
	if (nag->configured && nag->height > 0) {
		sweets_nag_render(nag);
	}
}

static const struct wl_surface_listener surface_listener = {
	.enter = surface_enter,
	.leave = surface_leave,
	.preferred_buffer_scale = surface_preferred_scale,
	.preferred_buffer_transform = surface_preferred_transform,
};

bool sweets_nag_surface_create(struct sweets_nag *nag) {
	nag->surface = wl_compositor_create_surface(nag->compositor);
	if (nag->surface == NULL) {
		return false;
	}
	wl_surface_add_listener(nag->surface, &surface_listener, nag);

	// NULL output lets the compositor place the bar on the focused output
	nag->layer_surface = zwlr_layer_shell_v1_get_layer_surface(
		nag->layer_shell, nag->surface, NULL,
		ZWLR_LAYER_SHELL_V1_LAYER_OVERLAY, "sweets-nag");
	if (nag->layer_surface == NULL) {
		return false;
	}
	zwlr_layer_surface_v1_add_listener(
		nag->layer_surface, &layer_listener, nag);
	zwlr_layer_surface_v1_set_anchor(
		nag->layer_surface, ZWLR_LAYER_SURFACE_V1_ANCHOR_TOP |
					    ZWLR_LAYER_SURFACE_V1_ANCHOR_LEFT |
					    ZWLR_LAYER_SURFACE_V1_ANCHOR_RIGHT);
	zwlr_layer_surface_v1_set_size(nag->layer_surface, 0, 1);
	wl_surface_commit(nag->surface);
	return true;
}

void sweets_nag_surface_destroy(struct sweets_nag *nag) {
	if (nag->layer_surface != NULL) {
		zwlr_layer_surface_v1_destroy(nag->layer_surface);
		nag->layer_surface = NULL;
	}
	if (nag->surface != NULL) {
		wl_surface_destroy(nag->surface);
		nag->surface = NULL;
	}
}
