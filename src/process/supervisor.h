#ifndef SWEETS_PROCESS_SUPERVISOR_H
#define SWEETS_PROCESS_SUPERVISOR_H

#include <stdint.h>
#include <sys/types.h>

struct wl_event_loop;
struct sweets_process_child;
struct sweets_process_supervisor;

// status is a wait status, or -1 when teardown releases an unreaped child
typedef void (*sweets_process_exit_func)(void *data, int status);

struct sweets_process_supervisor *sweets_process_supervisor_create(
	struct wl_event_loop *event_loop);

void sweets_process_supervisor_destroy(
	struct sweets_process_supervisor *supervisor);

void sweets_process_child_terminate(
	struct sweets_process_child *child, uint32_t grace_ms);

pid_t sweets_process_child_pid(const struct sweets_process_child *child);

#endif
