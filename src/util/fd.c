#include "util/fd.h"

#include <fcntl.h>

void sweets_fd_set_cloexec_nonblock(int fd) {
	int fl = fcntl(fd, F_GETFL, 0);
	if (fl >= 0) {
		fcntl(fd, F_SETFL, fl | O_NONBLOCK);
	}
	int fd_fl = fcntl(fd, F_GETFD, 0);
	if (fd_fl >= 0) {
		fcntl(fd, F_SETFD, fd_fl | FD_CLOEXEC);
	}
}
