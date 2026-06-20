#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdbool.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

#include "diagnostics/log_session.h"

static bool make_directory_tree(const char *path) {
	char copy[PATH_MAX];
	if (snprintf(copy, sizeof(copy), "%s", path) >= (int)sizeof(copy)) {
		errno = ENAMETOOLONG;
		return false;
	}

	for (char *cursor = copy + 1; *cursor != '\0'; cursor++) {
		if (*cursor != '/') {
			continue;
		}
		*cursor = '\0';
		if (mkdir(copy, 0700) < 0 && errno != EEXIST) {
			return false;
		}
		*cursor = '/';
	}

	return mkdir(copy, 0700) == 0 || errno == EEXIST;
}

static int open_state_dir(const char *path) {
	if (!make_directory_tree(path)) {
		return -1;
	}

	return open(path, O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW);
}

static int open_private_child_dir(int parent_fd, const char *name) {
	if (mkdirat(parent_fd, name, 0700) < 0 && errno != EEXIST) {
		return -1;
	}

	int fd = openat(parent_fd, name,
		O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW);
	if (fd < 0) {
		return -1;
	}
	if (fchmod(fd, 0700) < 0) {
		close(fd);
		return -1;
	}
	return fd;
}

static bool append_decimal(const char **cursor, const char *end, size_t count) {
	for (size_t index = 0; index < count; index++) {
		if (*cursor == end || **cursor < '0' || **cursor > '9') {
			return false;
		}
		(*cursor)++;
	}
	return true;
}

static bool consume_char(const char **cursor, const char *end, char expected) {
	if (*cursor == end || **cursor != expected) {
		return false;
	}
	(*cursor)++;
	return true;
}

// Only Sweets-created regular session files are eligible for deletion
static bool is_session_log_name(const char *name) {
	static const char prefix[] = "sweets-";
	const size_t suffix_len = strlen(".log");
	const size_t name_len = strlen(name);
	if (strncmp(name, prefix, sizeof(prefix) - 1) != 0 ||
		name_len < sizeof(prefix) - 1 + 8 + 1 + 6 + 1 + 9 + 2 + 1 +
				   suffix_len ||
		strcmp(name + name_len - suffix_len, ".log") != 0) {
		return false;
	}

	const char *cursor = name + sizeof(prefix) - 1;
	const char *end = name + name_len - suffix_len;
	if (!append_decimal(&cursor, end, 8) ||
		!consume_char(&cursor, end, 'T') ||
		!append_decimal(&cursor, end, 6) ||
		!consume_char(&cursor, end, '.') ||
		!append_decimal(&cursor, end, 9) ||
		!consume_char(&cursor, end, 'Z') ||
		!consume_char(&cursor, end, '-')) {
		return false;
	}

	size_t pid_len = 0;
	while (cursor != end && *cursor >= '0' && *cursor <= '9') {
		cursor++;
		pid_len++;
	}
	return cursor == end && pid_len > 0 && pid_len <= 10;
}

static size_t oldest_name(
	char names[SWEETS_LOG_SESSION_COUNT][NAME_MAX + 1], size_t count) {
	size_t oldest = 0;
	for (size_t index = 1; index < count; index++) {
		if (strcmp(names[index], names[oldest]) < 0) {
			oldest = index;
		}
	}
	return oldest;
}

static bool prune_sessions(int sessions_fd) {
	int scan_fd = dup(sessions_fd);
	if (scan_fd < 0) {
		return false;
	}
	DIR *dir = fdopendir(scan_fd);
	if (dir == NULL) {
		close(scan_fd);
		return false;
	}

	bool complete = true;
	size_t count = 0;
	char retained[SWEETS_LOG_SESSION_COUNT][NAME_MAX + 1] = {{0}};
	struct dirent *entry;
	while ((entry = readdir(dir)) != NULL) {
		if (!is_session_log_name(entry->d_name)) {
			continue;
		}

		struct stat statbuf;
		if (fstatat(sessions_fd, entry->d_name, &statbuf,
			    AT_SYMLINK_NOFOLLOW) < 0 ||
			!S_ISREG(statbuf.st_mode)) {
			continue;
		}

		if (count < SWEETS_LOG_SESSION_COUNT) {
			snprintf(retained[count], sizeof(retained[count]), "%s",
				entry->d_name);
			count++;
			continue;
		}

		size_t oldest = oldest_name(retained, count);
		if (strcmp(entry->d_name, retained[oldest]) > 0) {
			if (unlinkat(sessions_fd, retained[oldest], 0) < 0) {
				complete = false;
			} else {
				snprintf(retained[oldest],
					sizeof(retained[oldest]), "%s",
					entry->d_name);
			}
		} else if (unlinkat(sessions_fd, entry->d_name, 0) < 0) {
			complete = false;
		}
	}

	if (closedir(dir) < 0) {
		complete = false;
	}
	return complete;
}

static int open_session_file(int sessions_fd, char *name, size_t name_len) {
	for (unsigned int attempt = 0; attempt < 128; attempt++) {
		struct timespec timestamp;
		if (clock_gettime(CLOCK_REALTIME, &timestamp) < 0) {
			return -1;
		}
		struct tm utc;
		if (gmtime_r(&timestamp.tv_sec, &utc) == NULL ||
			strftime(name, name_len, "sweets-%Y%m%dT%H%M%S",
				&utc) == 0) {
			errno = EOVERFLOW;
			return -1;
		}

		size_t prefix_len = strlen(name);
		if (snprintf(name + prefix_len, name_len - prefix_len,
			    ".%09ldZ-%ld.log", timestamp.tv_nsec,
			    (long)getpid()) >= (int)(name_len - prefix_len)) {
			errno = ENAMETOOLONG;
			return -1;
		}

		int fd = openat(sessions_fd, name,
			O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC | O_NOFOLLOW,
			0600);
		if (fd >= 0) {
			if (fchmod(fd, 0600) == 0) {
				return fd;
			}
			int saved_errno = errno;
			close(fd);
			unlinkat(sessions_fd, name, 0);
			errno = saved_errno;
			return -1;
		}
		if (errno != EEXIST) {
			return -1;
		}
	}

	errno = EEXIST;
	return -1;
}

static bool update_latest_log(int sweets_fd, const char *name) {
	char target[NAME_MAX + 16];
	if (snprintf(target, sizeof(target), "sessions/%s", name) >=
		(int)sizeof(target)) {
		errno = ENAMETOOLONG;
		return false;
	}

	for (unsigned int attempt = 0; attempt < 128; attempt++) {
		char temporary[NAME_MAX + 32];
		int length = snprintf(temporary, sizeof(temporary),
			".sweets.log.%ld.%u", (long)getpid(), attempt);
		if (length < 0 || length >= (int)sizeof(temporary)) {
			errno = ENAMETOOLONG;
			return false;
		}
		if (symlinkat(target, sweets_fd, temporary) < 0) {
			if (errno == EEXIST) {
				continue;
			}
			return false;
		}
		if (renameat(sweets_fd, temporary, sweets_fd, "sweets.log") ==
			0) {
			return true;
		}
		int saved_errno = errno;
		unlinkat(sweets_fd, temporary, 0);
		errno = saved_errno;
		return false;
	}

	errno = EEXIST;
	return false;
}

bool sweets_log_session_open(
	const char *state_dir, struct sweets_log_session *session) {
	memset(session, 0, sizeof(*session));
	session->fd = -1;

	int state_fd = open_state_dir(state_dir);
	if (state_fd < 0) {
		return false;
	}
	int sweets_fd = open_private_child_dir(state_fd, "sweets");
	close(state_fd);
	if (sweets_fd < 0) {
		return false;
	}
	int sessions_fd = open_private_child_dir(sweets_fd, "sessions");
	if (sessions_fd < 0) {
		close(sweets_fd);
		return false;
	}

	char name[NAME_MAX + 1];
	int fd = open_session_file(sessions_fd, name, sizeof(name));
	if (fd < 0) {
		close(sessions_fd);
		close(sweets_fd);
		return false;
	}

	if (snprintf(session->path, sizeof(session->path),
		    "%s/sweets/sessions/%s", state_dir,
		    name) >= (int)sizeof(session->path)) {
		close(fd);
		unlinkat(sessions_fd, name, 0);
		close(sessions_fd);
		close(sweets_fd);
		errno = ENAMETOOLONG;
		return false;
	}
	session->fd = fd;
	session->latest_updated = update_latest_log(sweets_fd, name);
	session->cleanup_complete =
		session->latest_updated && prune_sessions(sessions_fd);
	close(sessions_fd);
	close(sweets_fd);
	return true;
}
