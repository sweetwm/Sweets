#ifndef SWEETS_CONFIG_WATCH_INTERNAL_H
#define SWEETS_CONFIG_WATCH_INTERNAL_H

#include <limits.h>
#include <stdbool.h>
#include <stddef.h>
#include <sys/types.h>
#include <time.h>

struct sweets_compositor;
struct wl_event_source;

#define SWEETS_RELOAD_DEBOUNCE_MS 75
#define SWEETS_RELOAD_POLL_MS 30000

struct file_stamp {
	bool exists;
	dev_t dev;
	ino_t ino;
	off_t size;
	struct timespec mtime;
};

// A config file whose changes should trigger a reload
struct watched_file {
	char *path;
	struct file_stamp stamp;
};

// One inotify watch on a directory containing watched files
struct watch_entry {
	int wd;
	char *dir;   // owned directory this watch covers
	bool parent; // true = the catch-watch for the user config dir's
		     // creation
};

struct sweets_config_watcher {
	struct sweets_compositor *compositor;
	int fd;
	struct wl_event_source *fd_source;
	struct wl_event_source *debounce_timer;
	struct wl_event_source *poll_timer;

	struct watch_entry *watches;
	size_t watch_count;
	size_t watch_capacity;

	struct watched_file *files;
	size_t file_count;
	size_t file_capacity;

	// catch creation of the user config dir when it does not exist yet
	bool watch_parent;
	char user_parent[PATH_MAX];
	char user_dir_base[PATH_MAX];
};

// watch_targets.c: build and stamp the watched-file/directory set
void sweets_watch_stamp_file(const char *path, struct file_stamp *stamp);
bool sweets_watch_stamp_changed(
	const struct file_stamp *old, const struct file_stamp *fresh);
void sweets_watch_clear_files(struct sweets_config_watcher *watcher);
void sweets_watch_clear_watches(struct sweets_config_watcher *watcher);
void sweets_watch_rebuild(struct sweets_config_watcher *watcher);
void sweets_watch_update_stamps(struct sweets_config_watcher *watcher);

#endif
