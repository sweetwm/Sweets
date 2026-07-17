#ifndef SWEETS_IPC_TRANSPORT_SECURITY_H
#define SWEETS_IPC_TRANSPORT_SECURITY_H

#include <stdbool.h>
#include <sys/types.h>

bool sweets_ipc_runtime_dir_is_secure(const char *path, uid_t expected_uid);
bool sweets_ipc_peer_credentials_supported(void);
bool sweets_ipc_peer_is_authorized(int fd, uid_t expected_uid);

#endif
