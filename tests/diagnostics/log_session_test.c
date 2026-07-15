#include <assert.h>
#include <dirent.h>
#include <limits.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#include "diagnostics/log_session.h"

static bool is_session_log(const char *name) {
	const size_t name_len = strlen(name);
	return name_len >= strlen("sweets-") + strlen(".log") &&
	       strncmp(name, "sweets-", strlen("sweets-")) == 0 &&
	       strcmp(name + strlen(name) - strlen(".log"), ".log") == 0;
}

static size_t count_session_logs(const char *sessions_dir) {
	DIR *dir = opendir(sessions_dir);
	assert(dir != NULL);
	size_t count = 0;
	struct dirent *entry;
	while ((entry = readdir(dir)) != NULL) {
		if (is_session_log(entry->d_name)) {
			count++;
		}
	}
	assert(closedir(dir) == 0);
	return count;
}

static void remove_tree(const char *path) {
	char sessions[PATH_MAX];
	assert(snprintf(sessions, sizeof(sessions), "%s/sweets/sessions",
		       path) < (int)sizeof(sessions));
	DIR *dir = opendir(sessions);
	assert(dir != NULL);
	struct dirent *entry;
	while ((entry = readdir(dir)) != NULL) {
		if (entry->d_name[0] != '.') {
			assert(unlinkat(dirfd(dir), entry->d_name, 0) == 0);
		}
	}
	assert(closedir(dir) == 0);
	assert(rmdir(sessions) == 0);
	assert(snprintf(sessions, sizeof(sessions), "%s/sweets", path) <
		(int)sizeof(sessions));
	char latest[PATH_MAX];
	assert(snprintf(latest, sizeof(latest), "%s/sweets.log", sessions) <
		(int)sizeof(latest));
	assert(unlink(latest) == 0);
	assert(rmdir(sessions) == 0);
	assert(rmdir(path) == 0);
}

int main(void) {
	char state_dir[] = "/tmp/sweets-log-session-XXXXXX";
	int temp_fd = mkstemp(state_dir);
	assert(temp_fd >= 0);
	assert(close(temp_fd) == 0);
	assert(unlink(state_dir) == 0);
	assert(mkdir(state_dir, 0700) == 0);

	struct sweets_log_session session = {.fd = -1};
	for (size_t index = 0; index < SWEETS_LOG_SESSION_COUNT + 2; index++) {
		assert(sweets_log_session_open(state_dir, &session));
		assert(session.fd >= 0);
		assert(session.latest_updated);
		assert(session.cleanup_complete);
		assert(close(session.fd) == 0);
	}

	char sweets_dir[PATH_MAX];
	char sessions_dir[PATH_MAX];
	assert(snprintf(sweets_dir, sizeof(sweets_dir), "%s/sweets",
		       state_dir) < (int)sizeof(sweets_dir));
	assert(snprintf(sessions_dir, sizeof(sessions_dir), "%s/sessions",
		       sweets_dir) < (int)sizeof(sessions_dir));
	assert(count_session_logs(sessions_dir) == SWEETS_LOG_SESSION_COUNT);

	struct stat statbuf;
	assert(stat(sweets_dir, &statbuf) == 0);
	assert((statbuf.st_mode & 0777) == 0700);
	assert(stat(sessions_dir, &statbuf) == 0);
	assert((statbuf.st_mode & 0777) == 0700);
	assert(stat(session.path, &statbuf) == 0);
	assert((statbuf.st_mode & 0777) == 0600);

	char latest_path[PATH_MAX];
	assert(snprintf(latest_path, sizeof(latest_path), "%s/sweets.log",
		       sweets_dir) < (int)sizeof(latest_path));
	char target[PATH_MAX];
	ssize_t target_len = readlink(latest_path, target, sizeof(target) - 1);
	assert(target_len > 0);
	target[target_len] = '\0';
	const char *name = strrchr(session.path, '/');
	assert(name != NULL);
	assert(strcmp(target, name - strlen("sessions")) == 0);

	remove_tree(state_dir);
	return 0;
}
