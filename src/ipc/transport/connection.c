#include "ipc/transport/connection.h"

#include <errno.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>
#include <wayland-server-core.h>
#include <wlr/util/log.h>

#include "ipc/transport/protocol.h"

struct sweets_ipc_connection {
	struct sweets_ipc *ipc;
	int fd;
	struct wl_event_source *fd_source;
	struct wl_event_source *timer;
	char request[SWEETS_IPC_MAX_REQUEST_SIZE + 1];
	size_t request_len;
	char *write_buf;
	size_t write_start;
	size_t write_end;
	size_t write_cap;
	uint32_t event_mask;
	bool request_done;
	bool close_after_write;
	bool subscribed;
	struct wl_list link;
};

static size_t connection_pending(const struct sweets_ipc_connection *client) {
	return client->write_end - client->write_start;
}

static void connection_destroy(struct sweets_ipc_connection *client) {
	wl_list_remove(&client->link);
	if (client->fd_source != NULL) {
		wl_event_source_remove(client->fd_source);
	}
	if (client->timer != NULL) {
		wl_event_source_remove(client->timer);
	}
	close(client->fd);
	free(client->write_buf);
	client->ipc->connection_count--;
	free(client);
}

static bool connection_queue(
	struct sweets_ipc_connection *client, const char *data, size_t len) {
	if (len == 0) {
		return true;
	}
	size_t pending = connection_pending(client);
	size_t limit = client->subscribed ? SWEETS_IPC_MAX_SUBSCRIBER_QUEUE
					  : SWEETS_IPC_MAX_RESPONSE_SIZE;
	if (len > limit - pending) {
		return false;
	}

	if (client->write_start > 0 &&
		client->write_cap - client->write_end < len) {
		memmove(client->write_buf,
			client->write_buf + client->write_start, pending);
		client->write_start = 0;
		client->write_end = pending;
	}
	if (client->write_cap - client->write_end < len) {
		size_t needed = pending + len;
		size_t cap = client->write_cap != 0 ? client->write_cap : 256;
		while (cap < needed) {
			cap = cap > limit / 2 ? limit : cap * 2;
		}
		char *grown = realloc(client->write_buf, cap);
		if (grown == NULL) {
			return false;
		}
		client->write_buf = grown;
		client->write_cap = cap;
	}
	memcpy(client->write_buf + client->write_end, data, len);
	client->write_end += len;
	return true;
}

static bool connection_flush(struct sweets_ipc_connection *client) {
	while (connection_pending(client) > 0) {
		ssize_t written = send(client->fd,
			client->write_buf + client->write_start,
			connection_pending(client), MSG_NOSIGNAL);
		if (written > 0) {
			client->write_start += (size_t)written;
			continue;
		}
		if (written < 0 && errno == EINTR) {
			continue;
		}
		if (written < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
			break;
		}
		return false;
	}
	if (connection_pending(client) == 0) {
		client->write_start = 0;
		client->write_end = 0;
	}
	return true;
}

static bool connection_update_events(struct sweets_ipc_connection *client) {
	uint32_t mask = 0;
	if (!client->request_done || client->subscribed) {
		mask |= WL_EVENT_READABLE;
	}
	if (connection_pending(client) > 0) {
		mask |= WL_EVENT_WRITABLE;
	}
	return mask != 0 &&
	       wl_event_source_fd_update(client->fd_source, mask) == 0;
}

static bool connection_arm_timeout(struct sweets_ipc_connection *client) {
	return client->timer != NULL &&
	       wl_event_source_timer_update(
		       client->timer, client->ipc->connection_timeout_ms) == 0;
}

static void connection_disarm_timeout(struct sweets_ipc_connection *client) {
	if (client->timer != NULL) {
		wl_event_source_remove(client->timer);
		client->timer = NULL;
	}
}

static bool connection_error(
	struct sweets_ipc_connection *client, const char *message) {
	client->request_done = true;
	client->close_after_write = true;
	return connection_arm_timeout(client) &&
	       connection_queue(client, message, strlen(message));
}

static bool connection_process_request(struct sweets_ipc_connection *client) {
	client->request_done = true;

	uint32_t event_mask = 0;
	int subscription =
		sweets_ipc_event_parse_subscribe(client->request, &event_mask);
	if (subscription < 0) {
		return connection_error(client,
			"ERR subscribe requires known events "
			"(focus view workspace layout title all)\n");
	}
	if (subscription > 0) {
		client->subscribed = true;
		client->event_mask = event_mask;
		connection_disarm_timeout(client);
		return connection_queue(client, "OK\n", 3);
	}

	client->close_after_write = true;
	if (!connection_arm_timeout(client)) {
		return false;
	}
	char *response =
		client->ipc->dispatch != NULL
			? client->ipc->dispatch(
				  client->ipc->dispatch_data, client->request)
			: NULL;
	if (response == NULL) {
		return connection_queue(client, "ERR out of memory\n",
			strlen("ERR out of memory\n"));
	}
	size_t response_len = strlen(response);
	bool queued;
	if (response_len > SWEETS_IPC_MAX_RESPONSE_SIZE) {
		const char *error = "ERR response too large\n";
		queued = connection_queue(client, error, strlen(error));
	} else {
		queued = connection_queue(client, response, response_len);
	}
	free(response);
	return queued;
}

static bool connection_read_request(struct sweets_ipc_connection *client) {
	char chunk[1024];
	for (;;) {
		ssize_t read_len = recv(client->fd, chunk, sizeof(chunk), 0);
		if (read_len > 0) {
			char *newline = memchr(chunk, '\n', (size_t)read_len);
			size_t frame_len = newline != NULL
						   ? (size_t)(newline - chunk)
						   : (size_t)read_len;
			if (memchr(chunk, '\0', frame_len) != NULL) {
				return connection_error(
					client, "ERR request contains NUL\n");
			}
			if (frame_len > SWEETS_IPC_MAX_REQUEST_SIZE -
						client->request_len) {
				return connection_error(
					client, "ERR request too long\n");
			}
			memcpy(client->request + client->request_len, chunk,
				frame_len);
			client->request_len += frame_len;
			if (newline == NULL) {
				continue;
			}
			if (newline + 1 != chunk + read_len) {
				return connection_error(client,
					"ERR one request per connection\n");
			}
			if (client->request_len > 0 &&
				client->request[client->request_len - 1] ==
					'\r') {
				client->request_len--;
			}
			client->request[client->request_len] = '\0';
			return connection_process_request(client);
		}
		if (read_len == 0) {
			return connection_error(
				client, "ERR incomplete request\n");
		}
		if (errno == EINTR) {
			continue;
		}
		if (errno == EAGAIN || errno == EWOULDBLOCK) {
			return true;
		}
		return false;
	}
}

static bool connection_check_subscriber_input(
	struct sweets_ipc_connection *client) {
	char byte;
	ssize_t read_len;
	do {
		read_len = recv(client->fd, &byte, 1, 0);
	} while (read_len < 0 && errno == EINTR);
	return read_len < 0 && (errno == EAGAIN || errno == EWOULDBLOCK);
}

static int connection_handle_fd(int fd, uint32_t mask, void *data) {
	(void)fd;
	struct sweets_ipc_connection *client = data;
	if ((mask & WL_EVENT_ERROR) != 0) {
		connection_destroy(client);
		return 0;
	}

	if ((mask & WL_EVENT_READABLE) != 0) {
		bool alive = client->subscribed
				     ? connection_check_subscriber_input(client)
				     : connection_read_request(client);
		if (!alive) {
			connection_destroy(client);
			return 0;
		}
	}
	if ((mask & WL_EVENT_HANGUP) != 0 &&
		(!client->request_done || client->subscribed)) {
		connection_destroy(client);
		return 0;
	}
	if (!connection_flush(client)) {
		connection_destroy(client);
		return 0;
	}
	if (client->close_after_write && connection_pending(client) == 0) {
		connection_destroy(client);
		return 0;
	}
	if (!connection_update_events(client)) {
		connection_destroy(client);
	}
	return 0;
}

static int connection_handle_timeout(void *data) {
	struct sweets_ipc_connection *client = data;
	connection_destroy(client);
	return 0;
}

void sweets_ipc_connections_init(struct sweets_ipc *ipc,
	struct wl_event_loop *event_loop, sweets_ipc_dispatch_func dispatch,
	void *dispatch_data) {
	ipc->event_loop = event_loop;
	ipc->dispatch = dispatch;
	ipc->dispatch_data = dispatch_data;
	ipc->connection_limit = SWEETS_IPC_DEFAULT_CONNECTION_LIMIT;
	ipc->connection_timeout_ms = SWEETS_IPC_DEFAULT_TIMEOUT_MS;
	wl_list_init(&ipc->connections);
}

bool sweets_ipc_connection_create(struct sweets_ipc *ipc, int fd) {
	if (ipc->connection_count >= ipc->connection_limit) {
		const char *error = "ERR IPC connection limit reached\n";
		ssize_t ignored;
		do {
			ignored = send(fd, error, strlen(error),
				MSG_DONTWAIT | MSG_NOSIGNAL);
		} while (ignored < 0 && errno == EINTR);
		close(fd);
		return false;
	}

	struct sweets_ipc_connection *client = calloc(1, sizeof(*client));
	if (client == NULL) {
		close(fd);
		return false;
	}
	client->ipc = ipc;
	client->fd = fd;
	client->fd_source = wl_event_loop_add_fd(ipc->event_loop, fd,
		WL_EVENT_READABLE, connection_handle_fd, client);
	client->timer = wl_event_loop_add_timer(
		ipc->event_loop, connection_handle_timeout, client);
	if (client->fd_source == NULL || client->timer == NULL ||
		!connection_arm_timeout(client)) {
		if (client->fd_source != NULL) {
			wl_event_source_remove(client->fd_source);
		}
		if (client->timer != NULL) {
			wl_event_source_remove(client->timer);
		}
		close(fd);
		free(client);
		return false;
	}
	wl_list_insert(&ipc->connections, &client->link);
	ipc->connection_count++;
	return true;
}

void sweets_ipc_connections_destroy(struct sweets_ipc *ipc) {
	struct sweets_ipc_connection *client;
	struct sweets_ipc_connection *tmp;
	wl_list_for_each_safe (client, tmp, &ipc->connections, link) {
		connection_destroy(client);
	}
}

void sweets_ipc_connections_broadcast(struct sweets_ipc *ipc,
	enum sweets_ipc_event event, const char *line, size_t len) {
	struct sweets_ipc_connection *client;
	struct sweets_ipc_connection *tmp;
	wl_list_for_each_safe (client, tmp, &ipc->connections, link) {
		if (!client->subscribed || (client->event_mask & event) == 0) {
			continue;
		}
		if (!connection_queue(client, line, len)) {
			wlr_log(WLR_INFO, "IPC subscriber too slow, dropping");
			connection_destroy(client);
			continue;
		}
		if (!connection_flush(client) ||
			!connection_update_events(client)) {
			connection_destroy(client);
		}
	}
}

bool sweets_ipc_connections_event_wanted(
	struct sweets_ipc *ipc, enum sweets_ipc_event event) {
	struct sweets_ipc_connection *client;
	wl_list_for_each (client, &ipc->connections, link) {
		if (client->subscribed && (client->event_mask & event) != 0) {
			return true;
		}
	}
	return false;
}
