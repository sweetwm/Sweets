#include <limits.h>
#include <stdio.h>
#include <stdlib.h>

#include "nag/nag.h"
#include "wlr-layer-shell-unstable-v1-client-protocol.h"

static void layer_configure(void *data, struct zwlr_layer_surface_v1 *surface,
	uint32_t serial, uint32_t width, uint32_t height) {
	struct sweets_nag_bar *bar = data;
	zwlr_layer_surface_v1_ack_configure(surface, serial);
	bar->configured = true;
	if (width > 0) {
		if (width > (uint32_t)INT_MAX) {
			fprintf(stderr,
				"sweetnag: output width is out of range\n");
			bar->nag->running = false;
			return;
		}
		bar->width = (int)width;
	}
	if (bar->width <= 0) {
		return;
	}

	int desired;
	if (!sweets_nag_content_height(bar, bar->width, &desired)) {
		fprintf(stderr, "sweetnag: cannot measure error bar\n");
		bar->nag->running = false;
		return;
	}
	if (desired != bar->height) {
		bar->height = desired;
		zwlr_layer_surface_v1_set_size(surface, 0, (uint32_t)desired);
	}
	if (!sweets_nag_render(bar)) {
		fprintf(stderr, "sweetnag: cannot render error bar\n");
		bar->nag->running = false;
	}
}

static void layer_closed(void *data, struct zwlr_layer_surface_v1 *surface) {
	struct sweets_nag_bar *bar = data;
	bar->nag->running = false;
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
	struct sweets_nag_bar *bar = data;
	if (factor < 1) {
		factor = 1;
	}
	if (factor == bar->scale) {
		return;
	}
	int previous_scale = bar->scale;
	bar->scale = factor;
	if (bar->configured && bar->height > 0 && !sweets_nag_render(bar)) {
		bar->scale = previous_scale;
		fprintf(stderr,
			"sweetnag: cannot render at preferred scale %d\n",
			factor);
	}
}

static const struct wl_surface_listener surface_listener = {
	.enter = surface_enter,
	.leave = surface_leave,
	.preferred_buffer_scale = surface_preferred_scale,
	.preferred_buffer_transform = surface_preferred_transform,
};

struct sweets_nag_bar *sweets_nag_add_output(
	struct sweets_nag *nag, struct wl_output *output, uint32_t name) {
	struct sweets_nag_bar *bar = calloc(1, sizeof(*bar));
	if (bar == NULL) {
		wl_output_destroy(output);
		return NULL;
	}
	bar->nag = nag;
	bar->output = output;
	bar->output_name = name;
	bar->scale = 1;
	wl_list_insert(&nag->bars, &bar->link);
	return bar;
}

bool sweets_nag_bar_materialize(struct sweets_nag_bar *bar) {
	if (bar->surface != NULL) {
		return true; // already built
	}
	struct sweets_nag *nag = bar->nag;
	bar->surface = wl_compositor_create_surface(nag->compositor);
	if (bar->surface == NULL) {
		return false;
	}
	if (wl_surface_add_listener(bar->surface, &surface_listener, bar) < 0) {
		wl_surface_destroy(bar->surface);
		bar->surface = NULL;
		return false;
	}

	bar->layer_surface = zwlr_layer_shell_v1_get_layer_surface(
		nag->layer_shell, bar->surface, bar->output,
		ZWLR_LAYER_SHELL_V1_LAYER_OVERLAY, "sweetnag");
	if (bar->layer_surface == NULL) {
		wl_surface_destroy(bar->surface);
		bar->surface = NULL;
		return false;
	}
	if (zwlr_layer_surface_v1_add_listener(
		    bar->layer_surface, &layer_listener, bar) < 0) {
		zwlr_layer_surface_v1_destroy(bar->layer_surface);
		bar->layer_surface = NULL;
		wl_surface_destroy(bar->surface);
		bar->surface = NULL;
		return false;
	}
	zwlr_layer_surface_v1_set_anchor(
		bar->layer_surface, ZWLR_LAYER_SURFACE_V1_ANCHOR_TOP |
					    ZWLR_LAYER_SURFACE_V1_ANCHOR_LEFT |
					    ZWLR_LAYER_SURFACE_V1_ANCHOR_RIGHT);
	zwlr_layer_surface_v1_set_size(bar->layer_surface, 0, 1);
	wl_surface_commit(bar->surface);
	return true;
}

bool sweets_nag_materialize_all(struct sweets_nag *nag) {
	bool materialized = false;
	struct sweets_nag_bar *bar;
	wl_list_for_each (bar, &nag->bars, link) {
		materialized |= sweets_nag_bar_materialize(bar);
	}
	nag->ready = true;
	return materialized;
}

void sweets_nag_bar_destroy(struct sweets_nag_bar *bar) {
	wl_list_remove(&bar->link);
	if (bar->layer_surface != NULL) {
		zwlr_layer_surface_v1_destroy(bar->layer_surface);
	}
	if (bar->surface != NULL) {
		wl_surface_destroy(bar->surface);
	}
	if (bar->output != NULL) {
		wl_output_destroy(bar->output);
	}
	free(bar);
}

void sweets_nag_remove_output(struct sweets_nag *nag, uint32_t name) {
	struct sweets_nag_bar *bar, *tmp;
	wl_list_for_each_safe (bar, tmp, &nag->bars, link) {
		if (bar->output_name == name) {
			sweets_nag_bar_destroy(bar);
			return;
		}
	}
}
