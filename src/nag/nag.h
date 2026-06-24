#ifndef SWEETS_NAG_H
#define SWEETS_NAG_H

#include <stdbool.h>
#include <stdint.h>
#include <wayland-client.h>

struct zwlr_layer_shell_v1;
struct zwlr_layer_surface_v1;

// Standalone layer-shell client that shows one dismissable error bar
struct sweets_nag {
	char *message;	   // owned body text read from stdin
	const char *title; // static heading

	struct wl_display *display;
	struct wl_registry *registry;
	struct wl_compositor *compositor;
	struct wl_shm *shm;
	struct zwlr_layer_shell_v1 *layer_shell;
	struct wl_seat *seat;
	struct wl_pointer *pointer;

	struct wl_surface *surface;
	struct zwlr_layer_surface_v1 *layer_surface;

	int width;	 // logical bar width from the last configure
	int height;	 // logical bar height we requested/committed
	int scale;	 // buffer scale (>= 1)
	bool configured; // first configure has arrived
	bool running;	 // cleared on dismiss or surface close
};

void sweets_nag_registry_init(struct sweets_nag *nag);
void sweets_nag_registry_finish(struct sweets_nag *nag);

bool sweets_nag_surface_create(struct sweets_nag *nag);
void sweets_nag_surface_destroy(struct sweets_nag *nag);

// Logical bar height needed to fit the text at a given logical width
int sweets_nag_content_height(struct sweets_nag *nag, int logical_width);
// Paint the current text into a fresh buffer and commit it
bool sweets_nag_render(struct sweets_nag *nag);

#endif
