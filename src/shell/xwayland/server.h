#ifndef SWEETS_XWAYLAND_SERVER_H
#define SWEETS_XWAYLAND_SERVER_H

#include <stdbool.h>

struct sweets_compositor;
struct wl_client;
struct wl_global;

bool sweets_xwayland_init(struct sweets_compositor *compositor);

void sweets_xwayland_finish(struct sweets_compositor *compositor);

// Flush queued X11 protocol messages immediately (FocusOut race mitigation)
void sweets_xwayland_flush(struct sweets_compositor *compositor);

struct wl_global *sweets_xwayland_shell_global(
	const struct sweets_compositor *compositor);

// True if client is Xwayland's own server connection
bool sweets_xwayland_is_server_client(
	const struct sweets_compositor *compositor,
	const struct wl_client *client);

#endif
