#ifndef SWEETS_CRASH_H
#define SWEETS_CRASH_H

void sweets_crash_handler_init(void);

// Publish an open regular-file descriptor or -1 before closing it
void sweets_crash_handler_set_log_fd(int fd);

#endif
