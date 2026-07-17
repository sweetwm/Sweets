#define _GNU_SOURCE // NOLINT(bugprone-reserved-identifier)

#include "ipc/transport/security.h"

#include <errno.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>

bool sweets_ipc_runtime_dir_is_secure(const char *path, uid_t expected_uid) {
	if (path == NULL || path[0] != '/') {
		errno = EINVAL;
		return false;
	}

	struct stat state;
	if (lstat(path, &state) < 0) {
		return false;
	}
	if (!S_ISDIR(state.st_mode)) {
		errno = ENOTDIR;
		return false;
	}
	if (state.st_uid != expected_uid || (state.st_mode & 0077) != 0 ||
		(state.st_mode & (S_IWUSR | S_IXUSR)) != (S_IWUSR | S_IXUSR)) {
		errno = EACCES;
		return false;
	}
	return true;
}

bool sweets_ipc_peer_credentials_supported(void) {
#if defined(__linux__) || defined(__FreeBSD__) || defined(__OpenBSD__) ||      \
	defined(__APPLE__)
	return true;
#else
	return false;
#endif
}

bool sweets_ipc_peer_is_authorized(int fd, uid_t expected_uid) {
#if defined(__linux__)
	struct ucred credentials = {0};
	socklen_t length = sizeof(credentials);
	if (getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &credentials, &length) <
		0) {
		return false;
	}
	if (length != sizeof(credentials)) {
		errno = EPROTO;
		return false;
	}
	if (credentials.uid != expected_uid) {
		errno = EACCES;
		return false;
	}
	return true;
#elif defined(__FreeBSD__) || defined(__OpenBSD__) || defined(__APPLE__)
	uid_t peer_uid;
	gid_t peer_gid;
	if (getpeereid(fd, &peer_uid, &peer_gid) < 0) {
		return false;
	}
	if (peer_uid != expected_uid) {
		errno = EACCES;
		return false;
	}
	return true;
#else
	(void)fd;
	(void)expected_uid;
	errno = ENOTSUP;
	return false;
#endif
}
