#ifndef SWEETS_PROCESS_PIPE_WRITER_H
#define SWEETS_PROCESS_PIPE_WRITER_H

#include <stdbool.h>
#include <stddef.h>

struct wl_event_loop;
struct sweets_pipe_writer;

// Takes ownership of fd and data, including on failure
struct sweets_pipe_writer *sweets_pipe_writer_create(
	struct wl_event_loop *event_loop, int fd, char *data, size_t len);

bool sweets_pipe_writer_active(const struct sweets_pipe_writer *writer);

void sweets_pipe_writer_destroy(struct sweets_pipe_writer *writer);

#endif
