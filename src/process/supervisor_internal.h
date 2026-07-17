#ifndef SWEETS_PROCESS_SUPERVISOR_INTERNAL_H
#define SWEETS_PROCESS_SUPERVISOR_INTERNAL_H

#include <stdbool.h>
#include <sys/types.h>
#include <wayland-server-core.h>

#include "process/supervisor.h"

struct sweets_process_supervisor {
	struct wl_event_loop *event_loop;
	struct wl_event_source *sigchld_source;
	struct wl_list children;
	bool destroying;
};

struct sweets_process_child {
	struct sweets_process_supervisor *supervisor;
	struct wl_list link;
	pid_t pid;
	char *name;
	bool linked;
	bool terminate_on_shutdown;
	bool terminating;
	struct wl_event_source *kill_timer;
	struct wl_event_source *exec_error_source;
	int exec_error_fd;
	sweets_process_exit_func on_exit;
	void *data;
};

struct sweets_process_child *sweets_process_child_prepare(
	struct sweets_process_supervisor *supervisor, const char *name,
	bool terminate_on_shutdown, sweets_process_exit_func on_exit,
	void *data);

void sweets_process_child_started(
	struct sweets_process_child *child, pid_t pid, int exec_error_fd);

void sweets_process_child_cancel(struct sweets_process_child *child);

void sweets_process_child_finish(
	struct sweets_process_child *child, int status);

void sweets_process_reap_children(struct sweets_process_supervisor *supervisor);

void sweets_process_signal_child(
	struct sweets_process_child *child, int signal_number);

#endif
