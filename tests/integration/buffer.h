#ifndef SWEETS_TEST_INTEGRATION_BUFFER_H
#define SWEETS_TEST_INTEGRATION_BUFFER_H

#include <stdbool.h>
#include <stdint.h>

struct lifecycle_buffer;
struct wl_shm;
struct wl_surface;

struct lifecycle_buffer_store {
	struct wl_shm *shm;
	struct lifecycle_buffer *head;
};

void lifecycle_buffer_store_init(
	struct lifecycle_buffer_store *store, struct wl_shm *shm);
bool lifecycle_buffer_attach(struct lifecycle_buffer_store *store,
	struct wl_surface *surface, int32_t width, int32_t height,
	uint32_t color);
void lifecycle_buffer_store_finish(struct lifecycle_buffer_store *store);

#endif
