#include <assert.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>

#include "session/capabilities.h"

static void make_directory(const char *path) {
	assert(mkdir(path, 0700) == 0);
}

static void command_path(
	char *path, size_t path_len, const char *bin, const char *name) {
	assert(snprintf(path, path_len, "%s/%s", bin, name) < (int)path_len);
}

static void add_command(const char *bin, const char *name) {
	char path[PATH_MAX];
	command_path(path, sizeof(path), bin, name);
	FILE *file = fopen(path, "w");
	assert(file != NULL);
	assert(fputs("#!/bin/sh\nexit 0\n", file) >= 0);
	assert(fclose(file) == 0);
	assert(chmod(path, 0700) == 0);
}

static void remove_command(const char *bin, const char *name) {
	char path[PATH_MAX];
	command_path(path, sizeof(path), bin, name);
	assert(unlink(path) == 0);
}

static int create_user_manager_socket(
	const char *runtime, char *path, size_t path_len) {
	char systemd_dir[PATH_MAX];
	assert(snprintf(systemd_dir, sizeof(systemd_dir), "%s/systemd",
		       runtime) < (int)sizeof(systemd_dir));
	make_directory(systemd_dir);
	assert(snprintf(path, path_len, "%s/private", systemd_dir) <
		(int)path_len);

	int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
	assert(fd >= 0);
	struct sockaddr_un address = {.sun_family = AF_UNIX};
	assert(strlen(path) < sizeof(address.sun_path));
	assert(snprintf(address.sun_path, sizeof(address.sun_path), "%s",
		       path) < (int)sizeof(address.sun_path));
	assert(bind(fd, (struct sockaddr *)&address, sizeof(address)) == 0);
	return fd;
}

static void assert_plan_none(struct sweets_session_plan plan) {
	assert(!plan.sync_activation);
	assert(!plan.sync_systemd);
	assert(!plan.manage_target);
	assert(!plan.use_scope);
}

int main(void) {
	char base[] = "/tmp/sweets-session-capabilities-XXXXXX";
	assert(mkdtemp(base) != NULL);
	char system_dir[PATH_MAX];
	char runtime[PATH_MAX];
	char bin[PATH_MAX];
	assert(snprintf(system_dir, sizeof(system_dir), "%s/system", base) <
		(int)sizeof(system_dir));
	assert(snprintf(runtime, sizeof(runtime), "%s/runtime", base) <
		(int)sizeof(runtime));
	assert(snprintf(bin, sizeof(bin), "%s/bin", base) < (int)sizeof(bin));
	make_directory(system_dir);
	make_directory(runtime);
	make_directory(bin);

	char manager_path[PATH_MAX];
	int manager_fd = create_user_manager_socket(
		runtime, manager_path, sizeof(manager_path));
	add_command(bin, "dbus-update-activation-environment");

	struct sweets_session_capabilities capabilities;
	sweets_session_capabilities_detect_at(
		&capabilities, system_dir, runtime, bin);
	assert(capabilities.dbus_update);
	assert(!capabilities.systemd_user);
	assert(!capabilities.systemd_scope);
	struct sweets_session_plan portable =
		sweets_session_plan_build(true, &capabilities);
	assert(portable.sync_activation);
	assert(!portable.sync_systemd);
	assert(!portable.manage_target);
	assert(!portable.use_scope);

	char fake_systemctl[PATH_MAX];
	command_path(fake_systemctl, sizeof(fake_systemctl), bin, "systemctl");
	make_directory(fake_systemctl);
	sweets_session_capabilities_detect_at(
		&capabilities, system_dir, runtime, bin);
	assert(!capabilities.systemd_user);
	assert(rmdir(fake_systemctl) == 0);

	add_command(bin, "systemctl");
	sweets_session_capabilities_detect_at(
		&capabilities, system_dir, runtime, bin);
	assert(capabilities.systemd_user);
	assert(!capabilities.systemd_scope);

	add_command(bin, "systemd-run");
	sweets_session_capabilities_detect_at(
		&capabilities, system_dir, runtime, bin);
	assert(capabilities.dbus_update);
	assert(capabilities.systemd_user);
	assert(capabilities.systemd_scope);
	struct sweets_session_plan systemd =
		sweets_session_plan_build(true, &capabilities);
	assert(systemd.sync_activation);
	assert(systemd.sync_systemd);
	assert(systemd.manage_target);
	assert(systemd.use_scope);
	assert_plan_none(sweets_session_plan_build(false, &capabilities));
	remove_command(bin, "dbus-update-activation-environment");
	sweets_session_capabilities_detect_at(
		&capabilities, system_dir, runtime, bin);
	assert(!capabilities.dbus_update);
	assert(capabilities.systemd_user);
	assert(capabilities.systemd_scope);
	struct sweets_session_plan no_updater =
		sweets_session_plan_build(true, &capabilities);
	assert(!no_updater.sync_activation);
	assert(!no_updater.sync_systemd);
	assert(no_updater.manage_target);
	assert(no_updater.use_scope);
	add_command(bin, "dbus-update-activation-environment");

	char missing[PATH_MAX];
	assert(snprintf(missing, sizeof(missing), "%s/missing", base) <
		(int)sizeof(missing));
	sweets_session_capabilities_detect_at(
		&capabilities, missing, runtime, bin);
	assert(capabilities.dbus_update);
	assert(!capabilities.systemd_user);
	assert(!capabilities.systemd_scope);

	assert(close(manager_fd) == 0);
	assert(unlink(manager_path) == 0);
	FILE *not_socket = fopen(manager_path, "w");
	assert(not_socket != NULL);
	assert(fclose(not_socket) == 0);
	sweets_session_capabilities_detect_at(
		&capabilities, system_dir, runtime, bin);
	assert(!capabilities.systemd_user);
	assert(!capabilities.systemd_scope);
	assert(unlink(manager_path) == 0);

	remove_command(bin, "systemd-run");
	remove_command(bin, "systemctl");
	remove_command(bin, "dbus-update-activation-environment");
	char systemd_dir[PATH_MAX];
	assert(snprintf(systemd_dir, sizeof(systemd_dir), "%s/systemd",
		       runtime) < (int)sizeof(systemd_dir));
	assert(rmdir(systemd_dir) == 0);
	assert(rmdir(bin) == 0);
	assert(rmdir(runtime) == 0);
	assert(rmdir(system_dir) == 0);
	assert(rmdir(base) == 0);
	return 0;
}
