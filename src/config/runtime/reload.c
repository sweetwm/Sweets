#include "config/reload.h"

#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/inotify.h>
#include <sys/stat.h>
#include <unistd.h>
#include <wayland-server-core.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "input/input.h"
#include "input/keyboard/keybindings.h"
#include "notify/config_error.h"
#include "output/output.h"
#include "workspace/workspace.h"

#define SWEETS_RELOAD_DEBOUNCE_MS 75
#define SWEETS_RELOAD_POLL_MS 30000
#define SWEETS_WATCH_COUNT 3

enum watch_kind {
	WATCH_SYSTEM_DIR,
	WATCH_USER_DIR,
	WATCH_USER_PARENT,
};

struct file_stamp {
	bool exists;
	dev_t dev;
	ino_t ino;
	off_t size;
	struct timespec mtime;
};

struct watch_entry {
	int wd;
	enum watch_kind kind;
};

struct sweets_config_watcher {
	struct sweets_compositor *compositor;
	int fd;
	struct wl_event_source *fd_source;
	struct wl_event_source *debounce_timer;
	struct wl_event_source *poll_timer;
	struct watch_entry watches[SWEETS_WATCH_COUNT];
	size_t watch_count;
	char system_path[PATH_MAX];
	char system_dir[PATH_MAX];
	char system_base[PATH_MAX];
	char user_path[PATH_MAX];
	char user_dir[PATH_MAX];
	char user_base[PATH_MAX];
	char user_parent[PATH_MAX];
	char user_dir_base[PATH_MAX];
	bool has_user_path;
	struct file_stamp system_stamp;
	struct file_stamp user_stamp;
};

static void set_cloexec_nonblock(int fd) {
	int fl = fcntl(fd, F_GETFL, 0);
	if (fl >= 0) {
		fcntl(fd, F_SETFL, fl | O_NONBLOCK);
	}
	int fd_fl = fcntl(fd, F_GETFD, 0);
	if (fd_fl >= 0) {
		fcntl(fd, F_SETFD, fd_fl | FD_CLOEXEC);
	}
}

static bool split_path(const char *path, char *dir, size_t dir_len, char *base,
	size_t base_len) {
	const char *slash = strrchr(path, '/');
	if (slash == NULL || slash == path) {
		return false;
	}
	size_t len = (size_t)(slash - path);
	if (len >= dir_len || strlen(slash + 1) >= base_len) {
		return false;
	}
	memcpy(dir, path, len);
	dir[len] = '\0';
	snprintf(base, base_len, "%s", slash + 1);
	return true;
}

static bool stamp_file(const char *path, struct file_stamp *stamp) {
	struct stat st;
	if (stat(path, &st) != 0) {
		memset(stamp, 0, sizeof(*stamp));
		return false;
	}
	stamp->exists = true;
	stamp->dev = st.st_dev;
	stamp->ino = st.st_ino;
	stamp->size = st.st_size;
	stamp->mtime = st.st_mtim;
	return true;
}

static bool stamp_changed(
	const struct file_stamp *old, const struct file_stamp *fresh) {
	return old->exists != fresh->exists || old->dev != fresh->dev ||
	       old->ino != fresh->ino || old->size != fresh->size ||
	       old->mtime.tv_sec != fresh->mtime.tv_sec ||
	       old->mtime.tv_nsec != fresh->mtime.tv_nsec;
}

static void update_stamps(struct sweets_config_watcher *watcher) {
	stamp_file(watcher->system_path, &watcher->system_stamp);
	if (watcher->has_user_path) {
		stamp_file(watcher->user_path, &watcher->user_stamp);
	}
}

static bool refresh_paths(struct sweets_config_watcher *watcher) {
	const char *system = sweets_config_system_path();
	if (strlen(system) >= sizeof(watcher->system_path)) {
		return false;
	}
	snprintf(watcher->system_path, sizeof(watcher->system_path), "%s",
		system);
	if (!split_path(watcher->system_path, watcher->system_dir,
		    sizeof(watcher->system_dir), watcher->system_base,
		    sizeof(watcher->system_base))) {
		return false;
	}

	watcher->has_user_path = sweets_config_user_path(
		watcher->user_path, sizeof(watcher->user_path));
	if (!watcher->has_user_path) {
		return true;
	}
	if (!split_path(watcher->user_path, watcher->user_dir,
		    sizeof(watcher->user_dir), watcher->user_base,
		    sizeof(watcher->user_base))) {
		watcher->has_user_path = false;
		return true;
	}
	if (!split_path(watcher->user_dir, watcher->user_parent,
		    sizeof(watcher->user_parent), watcher->user_dir_base,
		    sizeof(watcher->user_dir_base))) {
		watcher->has_user_path = false;
	}
	return true;
}

static void clear_watches(struct sweets_config_watcher *watcher) {
	for (size_t i = 0; i < watcher->watch_count; i++) {
		inotify_rm_watch(watcher->fd, watcher->watches[i].wd);
	}
	watcher->watch_count = 0;
}

static void drain_inotify(struct sweets_config_watcher *watcher) {
	char buf[4096];
	for (;;) {
		ssize_t n = read(watcher->fd, buf, sizeof(buf));
		if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
			return;
		}
		if (n <= 0) {
			return;
		}
	}
}

static void add_watch(struct sweets_config_watcher *watcher, const char *dir,
	enum watch_kind kind) {
	if (watcher->watch_count == SWEETS_WATCH_COUNT) {
		return;
	}
	uint32_t mask = IN_CLOSE_WRITE | IN_CREATE | IN_DELETE | IN_MOVED_FROM |
			IN_MOVED_TO | IN_ATTRIB | IN_DELETE_SELF | IN_MOVE_SELF;
	int wd = inotify_add_watch(watcher->fd, dir, mask);
	if (wd < 0) {
		wlr_log(WLR_DEBUG, "config watch skipped %s: %s", dir,
			strerror(errno));
		return;
	}
	watcher->watches[watcher->watch_count++] =
		(struct watch_entry){.wd = wd, .kind = kind};
}

static void refresh_watches(struct sweets_config_watcher *watcher) {
	clear_watches(watcher);
	drain_inotify(watcher);
	if (!refresh_paths(watcher)) {
		wlr_log(WLR_ERROR, "config watch paths are too long");
		return;
	}
	add_watch(watcher, watcher->system_dir, WATCH_SYSTEM_DIR);
	if (!watcher->has_user_path) {
		return;
	}
	add_watch(watcher, watcher->user_dir, WATCH_USER_DIR);
	if (access(watcher->user_dir, F_OK) != 0) {
		add_watch(watcher, watcher->user_parent, WATCH_USER_PARENT);
	}
}

static enum watch_kind watch_kind_for(
	struct sweets_config_watcher *watcher, int wd) {
	for (size_t i = 0; i < watcher->watch_count; i++) {
		if (watcher->watches[i].wd == wd) {
			return watcher->watches[i].kind;
		}
	}
	return WATCH_USER_DIR;
}

static bool event_name_matches(
	const struct inotify_event *event, const char *name) {
	return event->len > 0 && strcmp(event->name, name) == 0;
}

static bool event_relevant(struct sweets_config_watcher *watcher,
	const struct inotify_event *event) {
	if ((event->mask & (IN_DELETE_SELF | IN_MOVE_SELF | IN_IGNORED)) != 0) {
		return true;
	}
	enum watch_kind kind = watch_kind_for(watcher, event->wd);
	switch (kind) {
	case WATCH_SYSTEM_DIR:
		return event_name_matches(event, watcher->system_base);
	case WATCH_USER_DIR:
		return event_name_matches(event, watcher->user_base);
	case WATCH_USER_PARENT:
		return event_name_matches(event, watcher->user_dir_base);
	}
	return false;
}

static void note_reload_attempt(struct sweets_compositor *compositor) {
	struct sweets_config_watcher *watcher = compositor->config_watcher;
	if (watcher == NULL) {
		return;
	}
	update_stamps(watcher);
	refresh_watches(watcher);
	wl_event_source_timer_update(
		watcher->poll_timer, SWEETS_RELOAD_POLL_MS);
}

bool sweets_config_reload(struct sweets_compositor *compositor) {
	struct sweets_config *fresh =
		sweets_config_load_report(NULL, &compositor->config_error);
	if (fresh == NULL) {
		wlr_log(WLR_ERROR, "config reload failed; keeping current");
		sweets_config_error_notify(compositor);
		note_reload_attempt(compositor);
		return false;
	}
	if (!sweets_config_apply_env(fresh)) {
		wlr_log(WLR_ERROR, "config env apply failed; keeping current");
		sweets_config_error_set(&compositor->config_error, NULL,
			"failed to apply configured environment");
		sweets_config_error_notify(compositor);
		sweets_config_destroy(fresh);
		note_reload_attempt(compositor);
		return false;
	}
	sweets_config_destroy(compositor->config);
	compositor->config = fresh;
	sweets_keybindings_reset(compositor);
	sweets_output_apply_config(compositor);
	sweets_workspace_apply_config(compositor);
	sweets_keyboard_apply_config(compositor);
	sweets_cursor_apply_config(compositor);
	sweets_libinput_apply_config(compositor);
	sweets_config_error_clear(&compositor->config_error);
	sweets_config_error_notify(compositor); // clears any visible error bar
	wlr_log(WLR_INFO, "config reloaded");
	note_reload_attempt(compositor);
	return true;
}

static int handle_debounce(void *data) {
	struct sweets_config_watcher *watcher = data;
	sweets_config_reload(watcher->compositor);
	return 0;
}

static int handle_poll(void *data) {
	struct sweets_config_watcher *watcher = data;
	struct file_stamp system_stamp;
	struct file_stamp user_stamp;
	stamp_file(watcher->system_path, &system_stamp);
	bool changed = stamp_changed(&watcher->system_stamp, &system_stamp);
	if (watcher->has_user_path) {
		stamp_file(watcher->user_path, &user_stamp);
		changed = changed ||
			  stamp_changed(&watcher->user_stamp, &user_stamp);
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
	char buf[4096];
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
	watcher->fd = inotify_init();
	if (watcher->fd < 0) {
		wlr_log(WLR_ERROR, "config watch inotify_init failed: %s",
			strerror(errno));
		free(watcher);
		return false;
	}
	set_cloexec_nonblock(watcher->fd);
	compositor->config_watcher = watcher;

	watcher->fd_source = wl_event_loop_add_fd(compositor->event_loop,
		watcher->fd, WL_EVENT_READABLE, handle_inotify, watcher);
	watcher->debounce_timer = wl_event_loop_add_timer(
		compositor->event_loop, handle_debounce, watcher);
	watcher->poll_timer = wl_event_loop_add_timer(
		compositor->event_loop, handle_poll, watcher);
	if (watcher->fd_source == NULL || watcher->debounce_timer == NULL ||
		watcher->poll_timer == NULL || !refresh_paths(watcher)) {
		sweets_config_watch_stop(compositor);
		return false;
	}

	refresh_watches(watcher);
	update_stamps(watcher);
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
	clear_watches(watcher);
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
