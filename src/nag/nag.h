#ifndef SWEETS_NAG_H
#define SWEETS_NAG_H

#include <stdbool.h>
#include <stdint.h>
#include <wayland-client.h>

struct zwlr_layer_shell_v1;
struct zwlr_layer_surface_v1;
struct sweets_nag;

struct sweets_nag_style {
	double bg[4];	  // bar background, straight RGBA
	double accent[4]; // left stripe
	double text[4];	  // title and message text
	const char
		*font; // pango font description, NULL = default; points at argv
};

// One error bar pinned to a single output
struct sweets_nag_bar {
	struct wl_list link; // sweets_nag.bars
	struct sweets_nag *nag;
	struct wl_output *output;
	uint32_t output_name; // registry name, for hotplug removal

	struct wl_surface *surface;
	struct zwlr_layer_surface_v1 *layer_surface;
	int width;	 // logical bar width from the last configure
	int height;	 // logical bar height we requested/committed
	int scale;	 // buffer scale (>= 1)
	bool configured; // first configure has arrived
};

// Standalone layer-shell client that shows the error bar on every output
struct sweets_nag {
	char *message;	   // owned body text read from stdin
	const char *title; // static heading
	struct sweets_nag_style style;

	struct wl_display *display;
	struct wl_registry *registry;
	struct wl_compositor *compositor;
	struct wl_shm *shm;
	struct zwlr_layer_shell_v1 *layer_shell;
	struct wl_seat *seat;
	struct wl_pointer *pointer;

	struct wl_list bars;	// sweets_nag_bar.link, one per output
	struct wl_list buffers; // private sweets_nag_buffer ownership
	bool ready;   // initial bars built; later outputs build at once
	bool running; // cleared on dismiss or surface close
};

bool sweets_nag_registry_init(struct sweets_nag *nag);
void sweets_nag_registry_finish(struct sweets_nag *nag);

struct sweets_nag_bar *sweets_nag_add_output(
	struct sweets_nag *nag, struct wl_output *output, uint32_t name);
void sweets_nag_remove_output(struct sweets_nag *nag, uint32_t name);

bool sweets_nag_bar_materialize(struct sweets_nag_bar *bar);
bool sweets_nag_materialize_all(struct sweets_nag *nag);
void sweets_nag_bar_destroy(struct sweets_nag_bar *bar);

bool sweets_nag_content_height(
	struct sweets_nag_bar *bar, int logical_width, int *height);
bool sweets_nag_render(struct sweets_nag_bar *bar);

#endif
