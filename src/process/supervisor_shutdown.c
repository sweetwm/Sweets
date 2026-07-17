#include "process/supervisor_internal.h"

#include <errno.h>
#include <signal.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <time.h>
#include <wayland-server-core.h>

#define SWEETS_SHUTDOWN_GRACE_MS 250
#define SWEETS_SHUTDOWN_REAP_MS 50
#define SWEETS_REAP_POLL_NS 5000000L

static int64_t monotonic_ms(void) {
	struct timespec now;
	if (clock_gettime(CLOCK_MONOTONIC, &now) < 0) {
		return -1;
	}
	return (int64_t)now.tv_sec * 1000 + now.tv_nsec / 1000000;
}

static bool shutdown_children_remain(
	struct sweets_process_supervisor *supervisor) {
	struct sweets_process_child *child;
	wl_list_for_each (child, &supervisor->children, link) {
		if (child->terminate_on_shutdown) {
			return true;
		}
	}
	return false;
}

static void reap_pause(void) {
	struct timespec remaining = {.tv_nsec = SWEETS_REAP_POLL_NS};
	while (nanosleep(&remaining, &remaining) < 0 && errno == EINTR) {
	}
}

static void reap_until(
	struct sweets_process_supervisor *supervisor, int64_t deadline) {
	int64_t now = monotonic_ms();
	while (shutdown_children_remain(supervisor) && now >= 0 &&
		now < deadline) {
		sweets_process_reap_children(supervisor);
		if (shutdown_children_remain(supervisor)) {
			reap_pause();
		}
		now = monotonic_ms();
	}
	sweets_process_reap_children(supervisor);
}

void sweets_process_supervisor_destroy(
	struct sweets_process_supervisor *supervisor) {
	if (supervisor == NULL) {
		return;
	}
	supervisor->destroying = true;
	if (supervisor->sigchld_source != NULL) {
		wl_event_source_remove(supervisor->sigchld_source);
	}

	struct sweets_process_child *child;
	wl_list_for_each (child, &supervisor->children, link) {
		if (child->terminate_on_shutdown) {
			sweets_process_signal_child(child, SIGTERM);
		}
	}
	int64_t now = monotonic_ms();
	reap_until(supervisor, now >= 0 ? now + SWEETS_SHUTDOWN_GRACE_MS : -1);
	wl_list_for_each (child, &supervisor->children, link) {
		if (child->terminate_on_shutdown) {
			sweets_process_signal_child(child, SIGKILL);
		}
	}
	now = monotonic_ms();
	reap_until(supervisor, now >= 0 ? now + SWEETS_SHUTDOWN_REAP_MS : -1);

	struct sweets_process_child *tmp;
	wl_list_for_each_safe (child, tmp, &supervisor->children, link) {
		sweets_process_child_finish(child, -1);
	}
	free(supervisor);
}
