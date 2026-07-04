#include "config/runtime/watch_internal.h"

#include <errno.h>
#include <stdlib.h>
#include <string.h>
#include <sys/inotify.h>
#include <sys/stat.h>
#include <unistd.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"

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

void sweets_watch_stamp_file(const char *path, struct file_stamp *stamp) {
	struct stat st;
	if (stat(path, &st) != 0) {
		memset(stamp, 0, sizeof(*stamp));
		return;
	}
	stamp->exists = true;
	stamp->dev = st.st_dev;
	stamp->ino = st.st_ino;
	stamp->size = st.st_size;
	stamp->mtime = st.st_mtim;
}

bool sweets_watch_stamp_changed(
	const struct file_stamp *old, const struct file_stamp *fresh) {
	return old->exists != fresh->exists || old->dev != fresh->dev ||
	       old->ino != fresh->ino || old->size != fresh->size ||
	       old->mtime.tv_sec != fresh->mtime.tv_sec ||
	       old->mtime.tv_nsec != fresh->mtime.tv_nsec;
}

void sweets_watch_clear_files(struct sweets_config_watcher *watcher) {
	for (size_t i = 0; i < watcher->file_count; i++) {
		free(watcher->files[i].path);
	}
	watcher->file_count = 0;
}

static void add_file(struct sweets_config_watcher *watcher, const char *path) {
	for (size_t i = 0; i < watcher->file_count; i++) {
		if (strcmp(watcher->files[i].path, path) == 0) {
			return;
		}
	}
	if (watcher->file_count == watcher->file_capacity) {
		size_t cap =
			watcher->file_capacity ? watcher->file_capacity * 2 : 8;
		struct watched_file *grown =
			realloc(watcher->files, cap * sizeof(*grown));
		if (grown == NULL) {
			return;
		}
		watcher->files = grown;
		watcher->file_capacity = cap;
	}
	char *copy = strdup(path);
	if (copy == NULL) {
		return;
	}
	struct watched_file *file = &watcher->files[watcher->file_count++];
	file->path = copy;
	sweets_watch_stamp_file(path, &file->stamp);
}

void sweets_watch_clear_watches(struct sweets_config_watcher *watcher) {
	for (size_t i = 0; i < watcher->watch_count; i++) {
		inotify_rm_watch(watcher->fd, watcher->watches[i].wd);
		free(watcher->watches[i].dir);
	}
	watcher->watch_count = 0;
}

static void drain_inotify(struct sweets_config_watcher *watcher) {
	char buf[4096];
	for (;;) {
		ssize_t n = read(watcher->fd, buf, sizeof(buf));
		if (n <= 0) {
			return;
		}
	}
}

// Watch a directory once; several files can share one directory watch
static void add_dir_watch(
	struct sweets_config_watcher *watcher, const char *dir, bool parent) {
	for (size_t i = 0; i < watcher->watch_count; i++) {
		if (strcmp(watcher->watches[i].dir, dir) == 0) {
			return;
		}
	}
	uint32_t mask = IN_CLOSE_WRITE | IN_CREATE | IN_DELETE | IN_MOVED_FROM |
			IN_MOVED_TO | IN_ATTRIB | IN_DELETE_SELF | IN_MOVE_SELF;
	int wd = inotify_add_watch(watcher->fd, dir, mask);
	if (wd < 0) {
		wlr_log(WLR_DEBUG, "config watch skipped %s: %s", dir,
			strerror(errno));
		return;
	}
	char *dir_copy = strdup(dir);
	if (dir_copy == NULL) {
		inotify_rm_watch(watcher->fd, wd);
		return;
	}
	if (watcher->watch_count == watcher->watch_capacity) {
		size_t cap = watcher->watch_capacity
				     ? watcher->watch_capacity * 2
				     : 8;
		struct watch_entry *grown =
			realloc(watcher->watches, cap * sizeof(*grown));
		if (grown == NULL) {
			inotify_rm_watch(watcher->fd, wd);
			free(dir_copy);
			return;
		}
		watcher->watches = grown;
		watcher->watch_capacity = cap;
	}
	watcher->watches[watcher->watch_count++] = (struct watch_entry){
		.wd = wd, .dir = dir_copy, .parent = parent};
}

void sweets_watch_rebuild(struct sweets_config_watcher *watcher) {
	sweets_watch_clear_watches(watcher);
	drain_inotify(watcher);
	sweets_watch_clear_files(watcher);
	watcher->watch_parent = false;

	add_file(watcher, sweets_config_system_path());

	char user_path[PATH_MAX];
	bool has_user = sweets_config_user_path(user_path, sizeof(user_path));
	if (has_user) {
		add_file(watcher, user_path);
	}

	const struct sweets_config *config = watcher->compositor->config;
	if (config != NULL) {
		for (size_t i = 0; i < config->source_count; i++) {
			add_file(watcher, config->sources[i]);
		}
	}

	char dir[PATH_MAX];
	char base[PATH_MAX];
	for (size_t i = 0; i < watcher->file_count; i++) {
		if (split_path(watcher->files[i].path, dir, sizeof(dir), base,
			    sizeof(base))) {
			add_dir_watch(watcher, dir, false);
		}
	}

	if (has_user &&
		split_path(user_path, dir, sizeof(dir), base, sizeof(base)) &&
		access(dir, F_OK) != 0 &&
		split_path(dir, watcher->user_parent,
			sizeof(watcher->user_parent), watcher->user_dir_base,
			sizeof(watcher->user_dir_base))) {
		watcher->watch_parent = true;
		add_dir_watch(watcher, watcher->user_parent, true);
	}
}

void sweets_watch_update_stamps(struct sweets_config_watcher *watcher) {
	for (size_t i = 0; i < watcher->file_count; i++) {
		sweets_watch_stamp_file(
			watcher->files[i].path, &watcher->files[i].stamp);
	}
}
