#ifndef SWEETS_IPC_SOCKET_H
#define SWEETS_IPC_SOCKET_H

#include <stdbool.h>
#include <stddef.h>

// Resolve the IPC socket path for a given Wayland display name into `buf`.
// Path is "$XDG_RUNTIME_DIR/sweets-<display>.sock". Shared by the compositor
// and the sweetsctl client so both agree without linking the compositor.
// Returns false if XDG_RUNTIME_DIR or `display` is missing, or `buf` too small.
bool sweets_ipc_socket_path(char *buf, size_t len, const char *display);

#endif
