#include "nag/buffer.h"

#include <stdlib.h>
#include <sys/mman.h>
#include <unistd.h>
#include <wayland-client.h>

#include "nag/nag.h"
#include "nag/render_limits.h"

struct sweets_nag_buffer {
	struct wl_list link;
	struct wl_buffer *wl_buffer;
	void *data;
	size_t size;
};

static void buffer_destroy(struct sweets_nag_buffer *buffer) {
	wl_list_remove(&buffer->link);
	if (buffer->wl_buffer != NULL) {
		wl_buffer_destroy(buffer->wl_buffer);
	}
	if (buffer->data != NULL) {
		munmap(buffer->data, buffer->size);
	}
	free(buffer);
}

static void buffer_release(void *data, struct wl_buffer *wl_buffer) {
	struct sweets_nag_buffer *buffer = data;
	buffer_destroy(buffer);
}

static const struct wl_buffer_listener buffer_listener = {
	.release = buffer_release,
};

struct sweets_nag_buffer *sweets_nag_buffer_create(struct sweets_nag *nag,
	const struct sweets_nag_buffer_geometry *geometry) {
	if (nag == NULL || nag->shm == NULL || geometry == NULL ||
		geometry->size == 0) {
		return NULL;
	}
	struct sweets_nag_buffer *buffer = calloc(1, sizeof(*buffer));
	if (buffer == NULL) {
		return NULL;
	}
	buffer->size = geometry->size;
	wl_list_insert(&nag->buffers, &buffer->link);

	int fd = memfd_create("sweetnag", MFD_CLOEXEC);
	if (fd < 0 || ftruncate(fd, (off_t)geometry->size) < 0) {
		if (fd >= 0) {
			close(fd);
		}
		buffer_destroy(buffer);
		return NULL;
	}
	buffer->data = mmap(NULL, geometry->size, PROT_READ | PROT_WRITE,
		MAP_SHARED, fd, 0);
	if (buffer->data == MAP_FAILED) {
		buffer->data = NULL;
		close(fd);
		buffer_destroy(buffer);
		return NULL;
	}

	struct wl_shm_pool *pool =
		wl_shm_create_pool(nag->shm, fd, (int32_t)geometry->size);
	if (pool == NULL) {
		close(fd);
		buffer_destroy(buffer);
		return NULL;
	}
	buffer->wl_buffer = wl_shm_pool_create_buffer(pool, 0, geometry->width,
		geometry->height, geometry->stride, WL_SHM_FORMAT_ARGB8888);
	wl_shm_pool_destroy(pool);
	close(fd);
	if (buffer->wl_buffer == NULL ||
		wl_buffer_add_listener(
			buffer->wl_buffer, &buffer_listener, buffer) < 0) {
		buffer_destroy(buffer);
		return NULL;
	}
	return buffer;
}

void *sweets_nag_buffer_data(struct sweets_nag_buffer *buffer) {
	return buffer != NULL ? buffer->data : NULL;
}

struct wl_buffer *sweets_nag_buffer_wl(struct sweets_nag_buffer *buffer) {
	return buffer != NULL ? buffer->wl_buffer : NULL;
}

void sweets_nag_buffer_discard(struct sweets_nag_buffer *buffer) {
	if (buffer != NULL) {
		buffer_destroy(buffer);
	}
}

void sweets_nag_buffers_finish(struct sweets_nag *nag) {
	struct sweets_nag_buffer *buffer, *tmp;
	wl_list_for_each_safe (buffer, tmp, &nag->buffers, link) {
		buffer_destroy(buffer);
	}
}
