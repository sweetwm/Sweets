#include "process/supervisor_internal.h"

#include <errno.h>
#include <limits.h>
#include <signal.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>
#include <wayland-server-core.h>
#include <wlr/util/log.h>

static void exec_error_close(struct sweets_process_child *child) {
	if (child->exec_error_source != NULL) {
		wl_event_source_remove(child->exec_error_source);
		child->exec_error_source = NULL;
	}
	if (child->exec_error_fd >= 0) {
		close(child->exec_error_fd);
		child->exec_error_fd = -1;
	}
}

static ssize_t exec_error_read(struct sweets_process_child *child) {
	int child_errno = 0;
	ssize_t result;
	do {
		result = read(child->exec_error_fd, &child_errno,
			sizeof(child_errno));
	} while (result < 0 && errno == EINTR);
	if (result == (ssize_t)sizeof(child_errno)) {
		wlr_log(WLR_ERROR, "failed to execute %s: %s", child->name,
			strerror(child_errno));
	}
	return result;
}

static int handle_exec_error(int fd, uint32_t mask, void *data) {
	struct sweets_process_child *child = data;
	ssize_t result = exec_error_read(child);
	if ((mask & (WL_EVENT_HANGUP | WL_EVENT_ERROR)) != 0 || result >= 0 ||
		(errno != EAGAIN && errno != EWOULDBLOCK)) {
		exec_error_close(child);
	}
	return 0;
}

void sweets_process_child_finish(
	struct sweets_process_child *child, int status) {
	if (child->linked) {
		wl_list_remove(&child->link);
		child->linked = false;
	}
	if (child->exec_error_fd >= 0) {
		exec_error_read(child);
	}
	exec_error_close(child);
	if (child->kill_timer != NULL) {
		wl_event_source_remove(child->kill_timer);
		child->kill_timer = NULL;
	}
	if (child->on_exit != NULL) {
		child->on_exit(child->data, status);
	}
	free(child->name);
	free(child);
}

static bool child_reap(struct sweets_process_child *child) {
	int status = 0;
	pid_t result;
	do {
		result = waitpid(child->pid, &status, WNOHANG);
	} while (result < 0 && errno == EINTR);
	if (result == child->pid) {
		sweets_process_child_finish(child, status);
		return true;
	}
	if (result < 0 && errno == ECHILD) {
		wlr_log(WLR_ERROR, "child %ld was reaped outside supervisor",
			(long)child->pid);
		sweets_process_child_finish(child, -1);
		return true;
	}
	if (result < 0) {
		wlr_log(WLR_ERROR, "waitpid failed for child %ld: %s",
			(long)child->pid, strerror(errno));
	}
	return false;
}

void sweets_process_reap_children(
	struct sweets_process_supervisor *supervisor) {
	struct sweets_process_child *child;
	struct sweets_process_child *tmp;
	wl_list_for_each_safe (child, tmp, &supervisor->children, link) {
		child_reap(child);
	}
}

static int handle_sigchld(int signal_number, void *data) {
	struct sweets_process_supervisor *supervisor = data;
	sweets_process_reap_children(supervisor);
	return 0;
}

void sweets_process_signal_child(
	struct sweets_process_child *child, int signal_number) {
	if (kill(-child->pid, signal_number) == 0) {
		return;
	}
	int group_errno = errno;
	if (kill(child->pid, signal_number) == 0 || errno == ESRCH) {
		return;
	}
	int child_errno = errno;
	if (group_errno != ESRCH) {
		wlr_log(WLR_ERROR, "failed to signal process group %ld: %s",
			(long)child->pid, strerror(group_errno));
	}
	wlr_log(WLR_ERROR, "failed to signal child %ld: %s", (long)child->pid,
		strerror(child_errno));
}

static int handle_kill_timeout(void *data) {
	struct sweets_process_child *child = data;
	wlr_log(WLR_INFO, "child %ld ignored SIGTERM; sending SIGKILL",
		(long)child->pid);
	sweets_process_signal_child(child, SIGKILL);
	return 0;
}

void sweets_process_child_terminate(
	struct sweets_process_child *child, uint32_t grace_ms) {
	if (child == NULL || child->terminating) {
		return;
	}
	child->terminating = true;
	sweets_process_signal_child(child, SIGTERM);
	int timeout = grace_ms > INT_MAX ? INT_MAX : (int)grace_ms;
	if (wl_event_source_timer_update(child->kill_timer, timeout) < 0) {
		wlr_log(WLR_ERROR, "failed to arm child termination timer");
		sweets_process_signal_child(child, SIGKILL);
	}
}

pid_t sweets_process_child_pid(const struct sweets_process_child *child) {
	return child != NULL ? child->pid : -1;
}

struct sweets_process_child *sweets_process_child_prepare(
	struct sweets_process_supervisor *supervisor, const char *name,
	bool terminate_on_shutdown, sweets_process_exit_func on_exit,
	void *data) {
	if (supervisor == NULL || supervisor->destroying || name == NULL) {
		return NULL;
	}
	struct sweets_process_child *child = calloc(1, sizeof(*child));
	if (child == NULL) {
		return NULL;
	}
	child->name = strdup(name);
	child->supervisor = supervisor;
	child->terminate_on_shutdown = terminate_on_shutdown;
	child->on_exit = on_exit;
	child->data = data;
	child->exec_error_fd = -1;
	child->kill_timer = wl_event_loop_add_timer(
		supervisor->event_loop, handle_kill_timeout, child);
	if (child->name == NULL || child->kill_timer == NULL) {
		sweets_process_child_cancel(child);
		return NULL;
	}
	return child;
}

void sweets_process_child_started(
	struct sweets_process_child *child, pid_t pid, int exec_error_fd) {
	child->pid = pid;
	child->exec_error_fd = exec_error_fd;
	wl_list_insert(&child->supervisor->children, &child->link);
	child->linked = true;
	child->exec_error_source = wl_event_loop_add_fd(
		child->supervisor->event_loop, exec_error_fd,
		WL_EVENT_READABLE | WL_EVENT_HANGUP | WL_EVENT_ERROR,
		handle_exec_error, child);
	if (child->exec_error_source == NULL) {
		wlr_log(WLR_ERROR, "failed to monitor exec status for %s",
			child->name);
		exec_error_close(child);
	}
}

void sweets_process_child_cancel(struct sweets_process_child *child) {
	if (child == NULL) {
		return;
	}
	if (child->kill_timer != NULL) {
		wl_event_source_remove(child->kill_timer);
	}
	free(child->name);
	free(child);
}

struct sweets_process_supervisor *sweets_process_supervisor_create(
	struct wl_event_loop *event_loop) {
	if (event_loop == NULL) {
		return NULL;
	}
	struct sweets_process_supervisor *supervisor =
		calloc(1, sizeof(*supervisor));
	if (supervisor == NULL) {
		return NULL;
	}
	supervisor->event_loop = event_loop;
	wl_list_init(&supervisor->children);
	supervisor->sigchld_source = wl_event_loop_add_signal(
		event_loop, SIGCHLD, handle_sigchld, supervisor);
	if (supervisor->sigchld_source == NULL) {
		free(supervisor);
		return NULL;
	}
	return supervisor;
}
