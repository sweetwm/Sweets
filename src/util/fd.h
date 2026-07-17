#ifndef SWEETS_UTIL_FD_H
#define SWEETS_UTIL_FD_H

#include <stdbool.h>

bool sweets_fd_set_cloexec_nonblock(int fd);

#endif
