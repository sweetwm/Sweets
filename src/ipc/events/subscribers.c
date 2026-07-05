#include "ipc/event.h"

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>
#include <wayland-server-core.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "ipc/events/internal.h"
#include "ipc/ipc.h"

#define SWEETS_IPC_SUB_MAX_QUEUE ((size_t)1024 * 1024)

struct sweets_ipc_subscriber {
	struct sweets_ipc *ipc;
	int fd;
	uint32_t mask;
	struct wl_event_source *read_source;  // detects hangup/EOF
	struct wl_event_source *write_source; // drains backlog, created lazily
	char *buf;
	size_t len;
	size_t cap;
	struct wl_list link; // sweets_ipc.subscribers
};

static void subscriber_destroy(struct sweets_ipc_subscriber *sub) {
	wl_list_remove(&sub->link);
	if (sub->read_source != NULL) {
		wl_event_source_remove(sub->read_source);
	}
	if (sub->write_source != NULL) {
		wl_event_source_remove(sub->write_source);
	}
	close(sub->fd);
	free(sub->buf);
	free(sub);
}

static int subscriber_handle_writable(int fd, uint32_t mask, void *data);

static void subscriber_flush(struct sweets_ipc_subscriber *sub) {
	while (sub->len > 0) {
		ssize_t written =
			send(sub->fd, sub->buf, sub->len, MSG_NOSIGNAL);
		if (written > 0) {
			memmove(sub->buf, sub->buf + written,
				sub->len - (size_t)written);
			sub->len -= (size_t)written;
		} else if (written < 0 && errno == EAGAIN) {
			break;
		} else {
			subscriber_destroy(sub);
			return;
		}
	}
	if (sub->len > 0 && sub->write_source == NULL) {
		struct wl_event_loop *loop = wl_display_get_event_loop(
			sub->ipc->compositor->wl_display);
		sub->write_source = wl_event_loop_add_fd(loop, sub->fd,
			WL_EVENT_WRITABLE, subscriber_handle_writable, sub);
	} else if (sub->len == 0 && sub->write_source != NULL) {
		wl_event_source_remove(sub->write_source);
		sub->write_source = NULL;
	}
}

static void subscriber_send(
	struct sweets_ipc_subscriber *sub, const char *data, size_t dlen) {
	if (sub->len + dlen > SWEETS_IPC_SUB_MAX_QUEUE) {
		wlr_log(WLR_INFO, "IPC subscriber too slow, dropping");
		subscriber_destroy(sub);
		return;
	}
	if (sub->len + dlen > sub->cap) {
		size_t cap = sub->cap != 0 ? sub->cap : 256;
		while (cap < sub->len + dlen) {
			cap *= 2;
		}
		char *buf = realloc(sub->buf, cap);
		if (buf == NULL) {
			subscriber_destroy(sub);
			return;
		}
		sub->buf = buf;
		sub->cap = cap;
	}
	memcpy(sub->buf + sub->len, data, dlen);
	sub->len += dlen;
	subscriber_flush(sub);
}

static int subscriber_handle_writable(int fd, uint32_t mask, void *data) {
	(void)fd;
	struct sweets_ipc_subscriber *sub = data;
	if (mask & (WL_EVENT_HANGUP | WL_EVENT_ERROR)) {
		subscriber_destroy(sub);
		return 0;
	}
	subscriber_flush(sub);
	return 0;
}

static int subscriber_handle_readable(int fd, uint32_t mask, void *data) {
	struct sweets_ipc_subscriber *sub = data;
	if (mask & (WL_EVENT_HANGUP | WL_EVENT_ERROR)) {
		subscriber_destroy(sub);
		return 0;
	}
	char discard[256];
	ssize_t n = recv(fd, discard, sizeof(discard), 0);
	if (n <= 0) {
		subscriber_destroy(sub);
	}
	return 0;
}

bool sweets_ipc_subscribe(struct sweets_ipc *ipc, int fd, uint32_t mask) {
	struct sweets_ipc_subscriber *sub = calloc(1, sizeof(*sub));
	if (sub == NULL) {
		return false;
	}
	sub->ipc = ipc;
	sub->fd = fd;
	sub->mask = mask;
	struct wl_event_loop *loop =
		wl_display_get_event_loop(ipc->compositor->wl_display);
	sub->read_source = wl_event_loop_add_fd(
		loop, fd, WL_EVENT_READABLE, subscriber_handle_readable, sub);
	if (sub->read_source == NULL) {
		free(sub);
		return false;
	}
	wl_list_insert(&ipc->subscribers, &sub->link);
	return true;
}

void sweets_ipc_broadcast(struct sweets_compositor *compositor,
	enum sweets_ipc_event event, const char *line, size_t len) {
	struct sweets_ipc *ipc = compositor->ipc;
	if (ipc == NULL || wl_list_empty(&ipc->subscribers)) {
		return;
	}
	struct sweets_ipc_subscriber *sub;
	struct sweets_ipc_subscriber *tmp;
	wl_list_for_each_safe (sub, tmp, &ipc->subscribers, link) {
		if ((sub->mask & event) == 0) {
			continue;
		}
		subscriber_send(sub, line, len);
	}
}

bool sweets_ipc_event_wanted(
	struct sweets_compositor *compositor, enum sweets_ipc_event event) {
	struct sweets_ipc *ipc = compositor->ipc;
	if (ipc == NULL) {
		return false;
	}
	struct sweets_ipc_subscriber *sub;
	wl_list_for_each (sub, &ipc->subscribers, link) {
		if ((sub->mask & event) != 0) {
			return true;
		}
	}
	return false;
}

void sweets_ipc_emit(
	struct sweets_compositor *compositor, enum sweets_ipc_event event) {
	char line[64];
	int len = snprintf(line, sizeof(line), "event %s\n",
		sweets_ipc_event_label(event));
	if (len <= 0) {
		return;
	}
	sweets_ipc_broadcast(compositor, event, line, (size_t)len);
}

void sweets_ipc_subscribers_destroy(struct sweets_ipc *ipc) {
	struct sweets_ipc_subscriber *sub;
	struct sweets_ipc_subscriber *tmp;
	wl_list_for_each_safe (sub, tmp, &ipc->subscribers, link) {
		subscriber_destroy(sub);
	}
}
