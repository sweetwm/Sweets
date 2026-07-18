#ifndef SWEETS_IPC_CLIENT_IO_H
#define SWEETS_IPC_CLIENT_IO_H

#include <stdbool.h>
#include <stddef.h>
#include <sys/types.h>

bool sweets_ipc_client_send_all(int fd, const void *data, size_t len);
ssize_t sweets_ipc_client_recv(int fd, void *buf, size_t len);

#endif
