#include "buffer.h"

#include <errno.h>
#include <limits.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <unistd.h>
#include <wayland-client.h>

struct lifecycle_buffer {
	struct lifecycle_buffer *next;
	struct lifecycle_buffer **prev_next;
	struct wl_buffer *proxy;
	void *mapping;
	size_t size;
};

static int create_file(size_t size) {
	char path[] = "/tmp/sweets-lifecycle-buffer.XXXXXX";
	int fd = mkstemp(path);
	if (fd < 0) {
		return -1;
	}
	unlink(path);
	while (ftruncate(fd, (off_t)size) < 0) {
		if (errno != EINTR) {
			close(fd);
			return -1;
		}
	}
	return fd;
}

static void buffer_unlink(struct lifecycle_buffer *buffer) {
	*buffer->prev_next = buffer->next;
	if (buffer->next != NULL) {
		buffer->next->prev_next = buffer->prev_next;
	}
}

static void buffer_destroy(struct lifecycle_buffer *buffer) {
	buffer_unlink(buffer);
	if (buffer->proxy != NULL) {
		wl_buffer_destroy(buffer->proxy);
	}
	munmap(buffer->mapping, buffer->size);
	free(buffer);
}

static void buffer_release(void *data, struct wl_buffer *proxy) {
	(void)proxy;
	buffer_destroy(data);
}

static const struct wl_buffer_listener buffer_listener = {
	.release = buffer_release,
};

void lifecycle_buffer_store_init(
	struct lifecycle_buffer_store *store, struct wl_shm *shm) {
	*store = (struct lifecycle_buffer_store){.shm = shm};
}

bool lifecycle_buffer_attach(struct lifecycle_buffer_store *store,
	struct wl_surface *surface, int32_t width, int32_t height,
	uint32_t color) {
	if (store == NULL || store->shm == NULL || surface == NULL ||
		width <= 0 || height <= 0 || (size_t)width > SIZE_MAX / 4U) {
		return false;
	}
	size_t stride = (size_t)width * 4U;
	if ((size_t)height > SIZE_MAX / stride) {
		return false;
	}
	size_t size = stride * (size_t)height;
	if (stride > INT32_MAX || size > INT32_MAX) {
		return false;
	}

	struct lifecycle_buffer *buffer = calloc(1, sizeof(*buffer));
	if (buffer == NULL) {
		return false;
	}
	int fd = create_file(size);
	if (fd < 0) {
		free(buffer);
		return false;
	}
	buffer->mapping =
		mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	if (buffer->mapping == MAP_FAILED) {
		close(fd);
		free(buffer);
		return false;
	}
	buffer->size = size;
	uint32_t *pixels = buffer->mapping;
	for (size_t i = 0; i < size / sizeof(*pixels); i++) {
		pixels[i] = color;
	}

	struct wl_shm_pool *pool =
		wl_shm_create_pool(store->shm, fd, (int32_t)size);
	close(fd);
	if (pool != NULL) {
		buffer->proxy = wl_shm_pool_create_buffer(pool, 0, width,
			height, (int32_t)stride, WL_SHM_FORMAT_XRGB8888);
		wl_shm_pool_destroy(pool);
	}
	if (buffer->proxy == NULL) {
		munmap(buffer->mapping, buffer->size);
		free(buffer);
		return false;
	}

	buffer->next = store->head;
	buffer->prev_next = &store->head;
	if (store->head != NULL) {
		store->head->prev_next = &buffer->next;
	}
	store->head = buffer;
	wl_buffer_add_listener(buffer->proxy, &buffer_listener, buffer);
	wl_surface_attach(surface, buffer->proxy, 0, 0);
	wl_surface_damage(surface, 0, 0, width, height);
	return true;
}

void lifecycle_buffer_store_finish(struct lifecycle_buffer_store *store) {
	while (store != NULL && store->head != NULL) {
		buffer_destroy(store->head);
	}
}
