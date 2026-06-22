#include "session/idle.h"

#include <stdlib.h>
#include <wayland-server-core.h>
#include <wlr/types/wlr_idle_inhibit_v1.h>
#include <wlr/types/wlr_idle_notify_v1.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "input/input.h"

struct sweets_idle_inhibitor {
	struct wl_list link;
	struct sweets_idle *idle;
	struct wlr_idle_inhibitor_v1 *wlr_inhibitor;
	struct wl_listener destroy;
};

struct sweets_idle {
	struct sweets_compositor *compositor;
	struct wlr_idle_notifier_v1 *notifier;
	struct wlr_idle_inhibit_manager_v1 *inhibit_manager;
	struct wl_list inhibitors; // sweets_idle_inhibitor.link
	struct wl_listener new_inhibitor;
	struct wl_listener inhibit_manager_destroy;
};

static void sync_inhibited(struct sweets_idle *idle) {
	if (idle->notifier == NULL) {
		return;
	}
	wlr_idle_notifier_v1_set_inhibited(
		idle->notifier, !wl_list_empty(&idle->inhibitors));
}

static void inhibitor_destroy(struct sweets_idle_inhibitor *inhibitor) {
	wl_list_remove(&inhibitor->link);
	wl_list_remove(&inhibitor->destroy.link);
	struct sweets_idle *idle = inhibitor->idle;
	free(inhibitor);
	sync_inhibited(idle);
}

static void handle_inhibitor_destroy(struct wl_listener *listener, void *data) {
	struct sweets_idle_inhibitor *inhibitor =
		wl_container_of(listener, inhibitor, destroy);
	inhibitor_destroy(inhibitor);
}

static void handle_new_inhibitor(struct wl_listener *listener, void *data) {
	struct sweets_idle *idle =
		wl_container_of(listener, idle, new_inhibitor);
	struct wlr_idle_inhibitor_v1 *wlr_inhibitor = data;

	struct sweets_idle_inhibitor *inhibitor = calloc(1, sizeof(*inhibitor));
	if (inhibitor == NULL) {
		wlr_log(WLR_ERROR, "failed to allocate idle inhibitor");
		return;
	}
	inhibitor->idle = idle;
	inhibitor->wlr_inhibitor = wlr_inhibitor;
	wl_list_insert(&idle->inhibitors, &inhibitor->link);

	inhibitor->destroy.notify = handle_inhibitor_destroy;
	wl_signal_add(&wlr_inhibitor->events.destroy, &inhibitor->destroy);

	sync_inhibited(idle);
}

static void handle_inhibit_manager_destroy(
	struct wl_listener *listener, void *data) {
	struct sweets_idle *idle =
		wl_container_of(listener, idle, inhibit_manager_destroy);
	wl_list_remove(&idle->new_inhibitor.link);
	wl_list_remove(&idle->inhibit_manager_destroy.link);
	idle->inhibit_manager = NULL;
}

struct sweets_idle *sweets_idle_create(struct sweets_compositor *compositor) {
	struct sweets_idle *idle = calloc(1, sizeof(*idle));
	if (idle == NULL) {
		return NULL;
	}
	idle->compositor = compositor;
	wl_list_init(&idle->inhibitors);

	idle->notifier = wlr_idle_notifier_v1_create(compositor->wl_display);
	if (idle->notifier == NULL) {
		wlr_log(WLR_ERROR, "failed to create idle notifier");
		free(idle);
		return NULL;
	}

	idle->inhibit_manager =
		wlr_idle_inhibit_v1_create(compositor->wl_display);
	if (idle->inhibit_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create idle inhibit manager");
		free(idle);
		return NULL;
	}

	idle->new_inhibitor.notify = handle_new_inhibitor;
	wl_signal_add(&idle->inhibit_manager->events.new_inhibitor,
		&idle->new_inhibitor);
	idle->inhibit_manager_destroy.notify = handle_inhibit_manager_destroy;
	wl_signal_add(&idle->inhibit_manager->events.destroy,
		&idle->inhibit_manager_destroy);

	wlr_log(WLR_INFO, "idle notify and idle inhibit enabled");
	return idle;
}

void sweets_idle_destroy(struct sweets_idle *idle) {
	if (idle == NULL) {
		return;
	}

	struct sweets_idle_inhibitor *inhibitor, *tmp;
	wl_list_for_each_safe (inhibitor, tmp, &idle->inhibitors, link) {
		inhibitor_destroy(inhibitor);
	}
	if (idle->inhibit_manager != NULL) {
		wl_list_remove(&idle->new_inhibitor.link);
		wl_list_remove(&idle->inhibit_manager_destroy.link);
	}
	free(idle);
}

void sweets_idle_notify_activity(struct sweets_seat *seat) {
	if (seat == NULL || seat->compositor == NULL ||
		seat->compositor->idle == NULL) {
		return;
	}
	struct sweets_idle *idle = seat->compositor->idle;
	if (idle->notifier == NULL || seat->wlr_seat == NULL) {
		return;
	}
	wlr_idle_notifier_v1_notify_activity(idle->notifier, seat->wlr_seat);
}
