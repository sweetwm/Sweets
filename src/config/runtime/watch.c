#include "config/reload.h"

#include <errno.h>
#include <fcntl.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/inotify.h>
#include <unistd.h>
#include <wayland-server-core.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/runtime/watch_internal.h"
#include "util/util.h"

static const struct watch_entry *entry_for_wd(
	const struct sweets_config_watcher *watcher, int wd) {
	for (size_t i = 0; i < watcher->watch_count; i++) {
		if (watcher->watches[i].wd == wd) {
			return &watcher->watches[i];
		}
	}
	return NULL;
}

static bool watches_file(
	const struct sweets_config_watcher *watcher, const char *path) {
	for (size_t i = 0; i < watcher->file_count; i++) {
		if (strcmp(watcher->files[i].path, path) == 0) {
			return true;
		}
	}
	return false;
}

static bool event_relevant(struct sweets_config_watcher *watcher,
	const struct inotify_event *event) {
	if ((event->mask & (IN_DELETE_SELF | IN_MOVE_SELF | IN_IGNORED)) != 0) {
		return true;
	}
	if (event->len == 0) {
		return false;
	}
	const struct watch_entry *entry = entry_for_wd(watcher, event->wd);
	if (entry == NULL) {
		return false;
	}
	if (entry->parent) {
		return strcmp(event->name, watcher->user_dir_base) == 0;
	}
	char path[PATH_MAX];
	if (snprintf(path, sizeof(path), "%s/%s", entry->dir, event->name) >=
		(int)sizeof(path)) {
		return false;
	}
	return watches_file(watcher, path);
}

void sweets_config_watch_note_reload(struct sweets_compositor *compositor) {
	struct sweets_config_watcher *watcher = compositor->config_watcher;
	if (watcher == NULL) {
		return;
	}
	sweets_watch_rebuild(watcher);
	sweets_watch_update_stamps(watcher);
	wl_event_source_timer_update(
		watcher->poll_timer, SWEETS_RELOAD_POLL_MS);
}

static int handle_debounce(void *data) {
	struct sweets_config_watcher *watcher = data;
	sweets_config_reload(watcher->compositor);
	return 0;
}

static int handle_poll(void *data) {
	struct sweets_config_watcher *watcher = data;
	bool changed = false;
	for (size_t i = 0; i < watcher->file_count; i++) {
		struct file_stamp fresh;
		sweets_watch_stamp_file(watcher->files[i].path, &fresh);
		if (sweets_watch_stamp_changed(
			    &watcher->files[i].stamp, &fresh)) {
			changed = true;
			break;
		}
	}
	if (changed) {
		wlr_log(WLR_INFO, "config file changed; reloading");
		sweets_config_reload(watcher->compositor);
	} else {
		wl_event_source_timer_update(
			watcher->poll_timer, SWEETS_RELOAD_POLL_MS);
	}
	return 0;
}

static int handle_inotify(int fd, uint32_t mask, void *data) {
	struct sweets_config_watcher *watcher = data;
	if ((mask & (WL_EVENT_HANGUP | WL_EVENT_ERROR)) != 0) {
		return 0;
	}

	bool relevant = false;
	char buf[4096]
		__attribute__((aligned(__alignof__(struct inotify_event))));
	for (;;) {
		ssize_t n = read(fd, buf, sizeof(buf));
		if (n < 0) {
			if (errno == EAGAIN || errno == EWOULDBLOCK) {
				break;
			}
			wlr_log(WLR_ERROR, "config watch read failed: %s",
				strerror(errno));
			break;
		}
		if (n == 0) {
			break;
		}
		for (char *ptr = buf; ptr < buf + n;) {
			struct inotify_event *event =
				(struct inotify_event *)ptr;
			relevant = relevant || event_relevant(watcher, event);
			ptr += sizeof(*event) + event->len;
		}
	}

	if (relevant) {
		wl_event_source_timer_update(
			watcher->debounce_timer, SWEETS_RELOAD_DEBOUNCE_MS);
	}
	return 0;
}

bool sweets_config_watch_start(struct sweets_compositor *compositor) {
	struct sweets_config_watcher *watcher = calloc(1, sizeof(*watcher));
	if (watcher == NULL) {
		return false;
	}
	watcher->compositor = compositor;
	watcher->fd = inotify_init1(IN_NONBLOCK | IN_CLOEXEC);
	if (watcher->fd < 0 && (errno == ENOSYS || errno == EINVAL)) {
		watcher->fd = inotify_init();
		if (watcher->fd >= 0 &&
			!sweets_fd_set_cloexec_nonblock(watcher->fd)) {
			int saved_errno = errno;
			close(watcher->fd);
			watcher->fd = -1;
			errno = saved_errno;
		}
	}
	if (watcher->fd < 0) {
		wlr_log(WLR_ERROR, "config watch inotify setup failed: %s",
			strerror(errno));
		free(watcher);
		return false;
	}
	compositor->config_watcher = watcher;

	watcher->fd_source = wl_event_loop_add_fd(compositor->event_loop,
		watcher->fd, WL_EVENT_READABLE, handle_inotify, watcher);
	watcher->debounce_timer = wl_event_loop_add_timer(
		compositor->event_loop, handle_debounce, watcher);
	watcher->poll_timer = wl_event_loop_add_timer(
		compositor->event_loop, handle_poll, watcher);
	if (watcher->fd_source == NULL || watcher->debounce_timer == NULL ||
		watcher->poll_timer == NULL) {
		sweets_config_watch_stop(compositor);
		return false;
	}

	sweets_watch_rebuild(watcher);
	sweets_watch_update_stamps(watcher);
	wl_event_source_timer_update(
		watcher->poll_timer, SWEETS_RELOAD_POLL_MS);
	wlr_log(WLR_INFO, "watching Lua config for hot reload");
	return true;
}

void sweets_config_watch_stop(struct sweets_compositor *compositor) {
	struct sweets_config_watcher *watcher = compositor->config_watcher;
	if (watcher == NULL) {
		return;
	}
	compositor->config_watcher = NULL;
	sweets_watch_clear_watches(watcher);
	sweets_watch_clear_files(watcher);
	free(watcher->watches);
	free(watcher->files);
	if (watcher->fd_source != NULL) {
		wl_event_source_remove(watcher->fd_source);
	}
	if (watcher->debounce_timer != NULL) {
		wl_event_source_remove(watcher->debounce_timer);
	}
	if (watcher->poll_timer != NULL) {
		wl_event_source_remove(watcher->poll_timer);
	}
	if (watcher->fd >= 0) {
		close(watcher->fd);
	}
	free(watcher);
}
