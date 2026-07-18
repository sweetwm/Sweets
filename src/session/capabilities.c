#include "session/capabilities.h"

#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static bool command_available(const char *name, const char *path) {
	if (path == NULL) {
		path = "/usr/bin:/bin";
	}
	const char *entry = path;
	for (;;) {
		const char *separator = strchr(entry, ':');
		size_t entry_len = separator != NULL
					   ? (size_t)(separator - entry)
					   : strlen(entry);
		char candidate[PATH_MAX];
		int written;
		if (entry_len > (size_t)INT_MAX) {
			written = -1;
		} else if (entry_len == 0) {
			written = snprintf(
				candidate, sizeof(candidate), "./%s", name);
		} else {
			written = snprintf(candidate, sizeof(candidate),
				"%.*s/%s", (int)entry_len, entry, name);
		}
		if (written >= 0 && written < (int)sizeof(candidate)) {
			struct stat stat_buffer;
			if (stat(candidate, &stat_buffer) == 0 &&
				S_ISREG(stat_buffer.st_mode) &&
				access(candidate, X_OK) == 0) {
				return true;
			}
		}
		if (separator == NULL) {
			return false;
		}
		entry = separator + 1;
	}
}

static bool directory_exists(const char *path) {
	struct stat stat_buffer;
	return path != NULL && stat(path, &stat_buffer) == 0 &&
	       S_ISDIR(stat_buffer.st_mode);
}

static bool user_manager_socket_exists(const char *runtime_dir) {
	if (runtime_dir == NULL) {
		return false;
	}
	char path[PATH_MAX];
	if (snprintf(path, sizeof(path), "%s/systemd/private", runtime_dir) >=
		(int)sizeof(path)) {
		return false;
	}
	struct stat stat_buffer;
	return stat(path, &stat_buffer) == 0 && S_ISSOCK(stat_buffer.st_mode);
}

void sweets_session_capabilities_detect_at(
	struct sweets_session_capabilities *capabilities,
	const char *systemd_system_dir, const char *runtime_dir,
	const char *path) {
	bool systemctl = command_available("systemctl", path);
	bool systemd_run = command_available("systemd-run", path);
	bool systemd_user = directory_exists(systemd_system_dir) && systemctl &&
			    user_manager_socket_exists(runtime_dir);
	*capabilities = (struct sweets_session_capabilities){
		.dbus_update = command_available(
			"dbus-update-activation-environment", path),
		.systemd_user = systemd_user,
		.systemd_scope = systemd_user && systemd_run,
	};
}

void sweets_session_capabilities_detect(
	struct sweets_session_capabilities *capabilities) {
	sweets_session_capabilities_detect_at(capabilities,
		"/run/systemd/system", getenv("XDG_RUNTIME_DIR"),
		getenv("PATH"));
}

struct sweets_session_plan sweets_session_plan_build(bool real_session,
	const struct sweets_session_capabilities *capabilities) {
	return (struct sweets_session_plan){
		.sync_activation = real_session && capabilities->dbus_update,
		.sync_systemd = real_session && capabilities->dbus_update &&
				capabilities->systemd_user,
		.manage_target = real_session && capabilities->systemd_user,
		.use_scope = real_session && capabilities->systemd_scope,
	};
}
