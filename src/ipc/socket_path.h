#ifndef SWEETS_IPC_SOCKET_PATH_H
#define SWEETS_IPC_SOCKET_PATH_H

#include <stdbool.h>
#include <stddef.h>

// Resolve "$XDG_RUNTIME_DIR/sweets-<display>.sock" into `buf`. Shared by the
// compositor and sweetsctl. False if env/`display` missing or `buf` too small
bool sweets_ipc_socket_path(char *buf, size_t len, const char *display);

#endif
