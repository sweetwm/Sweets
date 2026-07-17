#include <assert.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>

#include "ipc/transport/security.h"

static void make_path(
	char *buf, size_t len, const char *base, const char *name) {
	int written = snprintf(buf, len, "%s/%s", base, name);
	assert(written > 0 && (size_t)written < len);
}

static void test_runtime_directory_validation(void) {
	char base[] = "/tmp/sweets-ipc-security-XXXXXX";
	assert(mkdtemp(base) != NULL);
	char runtime[256];
	char link[256];
	char file[256];
	make_path(runtime, sizeof(runtime), base, "runtime");
	make_path(link, sizeof(link), base, "runtime-link");
	make_path(file, sizeof(file), base, "file");
	assert(mkdir(runtime, 0700) == 0);

	uid_t uid = geteuid();
	assert(sweets_ipc_runtime_dir_is_secure(runtime, uid));
	assert(!sweets_ipc_runtime_dir_is_secure("relative/runtime", uid));
	assert(!sweets_ipc_runtime_dir_is_secure(runtime, uid == 0 ? 1 : 0));

	assert(chmod(runtime, 0750) == 0);
	assert(!sweets_ipc_runtime_dir_is_secure(runtime, uid));
	assert(chmod(runtime, 0500) == 0);
	assert(!sweets_ipc_runtime_dir_is_secure(runtime, uid));
	assert(chmod(runtime, 0700) == 0);

	assert(symlink(runtime, link) == 0);
	assert(!sweets_ipc_runtime_dir_is_secure(link, uid));
	int fd = open(file, O_CREAT | O_EXCL | O_WRONLY | O_CLOEXEC, 0600);
	assert(fd >= 0);
	close(fd);
	assert(!sweets_ipc_runtime_dir_is_secure(file, uid));

	assert(unlink(file) == 0);
	assert(unlink(link) == 0);
	assert(rmdir(runtime) == 0);
	assert(rmdir(base) == 0);
}

static void test_peer_credentials(void) {
	assert(sweets_ipc_peer_credentials_supported());
	int pair[2];
	assert(socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, pair) == 0);
	uid_t uid = geteuid();
	assert(sweets_ipc_peer_is_authorized(pair[0], uid));
	assert(!sweets_ipc_peer_is_authorized(pair[0], uid == 0 ? 1 : 0));
	close(pair[0]);
	close(pair[1]);

	int pipe_fds[2];
	assert(pipe(pipe_fds) == 0);
	assert(!sweets_ipc_peer_is_authorized(pipe_fds[0], uid));
	close(pipe_fds[0]);
	close(pipe_fds[1]);
}

int main(void) {
	test_runtime_directory_validation();
	test_peer_credentials();
	return 0;
}
