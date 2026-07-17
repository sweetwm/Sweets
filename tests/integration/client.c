#include "client.h"

#include <errno.h>
#include <poll.h>
#include <wayland-client.h>

bool lifecycle_client_dispatch(struct wl_display *display, int timeout_ms) {
	while (wl_display_prepare_read(display) != 0) {
		if (wl_display_dispatch_pending(display) < 0) {
			return false;
		}
	}

	bool wants_write = false;
	if (wl_display_flush(display) < 0) {
		if (errno != EAGAIN) {
			wl_display_cancel_read(display);
			return false;
		}
		wants_write = true;
	}
	struct pollfd descriptor = {
		.fd = wl_display_get_fd(display),
		.events = POLLIN | (wants_write ? POLLOUT : 0),
	};
	int result = poll(&descriptor, 1, timeout_ms);
	if (result < 0) {
		wl_display_cancel_read(display);
		return errno == EINTR;
	}
	if (result == 0) {
		wl_display_cancel_read(display);
		return true;
	}
	if ((descriptor.revents & (POLLERR | POLLHUP | POLLNVAL)) != 0) {
		wl_display_cancel_read(display);
		return false;
	}
	if (wants_write && (descriptor.revents & POLLOUT) != 0 &&
		wl_display_flush(display) < 0 && errno != EAGAIN) {
		wl_display_cancel_read(display);
		return false;
	}
	if ((descriptor.revents & POLLIN) != 0) {
		if (wl_display_read_events(display) < 0) {
			return false;
		}
		return wl_display_dispatch_pending(display) >= 0;
	}
	wl_display_cancel_read(display);
	return true;
}
