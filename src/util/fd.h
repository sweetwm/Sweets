#ifndef SWEETS_UTIL_FD_H
#define SWEETS_UTIL_FD_H

// Best-effort O_NONBLOCK + FD_CLOEXEC for event-loop fds
void sweets_fd_set_cloexec_nonblock(int fd);

#endif
