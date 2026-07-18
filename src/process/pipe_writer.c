#include "process/pipe_writer.h"

#include <errno.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <wayland-server-core.h>
#include <wlr/util/log.h>

struct sweets_pipe_writer {
	struct wl_event_source *source;
	int fd;
	char *data;
	size_t len;
	size_t offset;
};

static void writer_close(struct sweets_pipe_writer *writer) {
	if (writer->source != NULL) {
		wl_event_source_remove(writer->source);
		writer->source = NULL;
	}
	if (writer->fd >= 0) {
		close(writer->fd);
		writer->fd = -1;
	}
	free(writer->data);
	writer->data = NULL;
}

static int handle_write(int fd, uint32_t mask, void *data) {
	struct sweets_pipe_writer *writer = data;
	while ((mask & WL_EVENT_WRITABLE) != 0 &&
		writer->offset < writer->len) {
		ssize_t written = write(fd, writer->data + writer->offset,
			writer->len - writer->offset);
		if (written > 0) {
			writer->offset += (size_t)written;
			continue;
		}
		if (written < 0 && errno == EINTR) {
			continue;
		}
		if (written < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
			return 0;
		}
		if (written < 0 && errno != EPIPE) {
			wlr_log(WLR_ERROR, "async pipe write failed: %s",
				strerror(errno));
		}
		writer_close(writer);
		return 0;
	}
	if (writer->offset == writer->len ||
		(mask & (WL_EVENT_HANGUP | WL_EVENT_ERROR)) != 0) {
		writer_close(writer);
	}
	return 0;
}

struct sweets_pipe_writer *sweets_pipe_writer_create(
	struct wl_event_loop *event_loop, int fd, char *data, size_t len) {
	if (event_loop == NULL || fd < 0 || (data == NULL && len > 0)) {
		if (fd >= 0) {
			close(fd);
		}
		free(data);
		return NULL;
	}
	struct sweets_pipe_writer *writer = calloc(1, sizeof(*writer));
	if (writer == NULL) {
		close(fd);
		free(data);
		return NULL;
	}
	writer->fd = fd;
	writer->data = data;
	writer->len = len;
	if (len == 0) {
		writer_close(writer);
		return writer;
	}
	writer->source = wl_event_loop_add_fd(event_loop, fd,
		WL_EVENT_WRITABLE | WL_EVENT_HANGUP | WL_EVENT_ERROR,
		handle_write, writer);
	if (writer->source == NULL) {
		sweets_pipe_writer_destroy(writer);
		return NULL;
	}
	return writer;
}

bool sweets_pipe_writer_active(const struct sweets_pipe_writer *writer) {
	return writer != NULL && writer->fd >= 0;
}

void sweets_pipe_writer_destroy(struct sweets_pipe_writer *writer) {
	if (writer == NULL) {
		return;
	}
	writer_close(writer);
	free(writer);
}
