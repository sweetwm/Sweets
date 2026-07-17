#ifndef SWEETS_SESSION_CAPABILITIES_H
#define SWEETS_SESSION_CAPABILITIES_H

#include <stdbool.h>

struct sweets_session_capabilities {
	bool dbus_update;
	bool systemd_user;
	bool systemd_scope;
};

struct sweets_session_plan {
	bool sync_activation;
	bool sync_systemd;
	bool manage_target;
	bool use_scope;
};

void sweets_session_capabilities_detect(
	struct sweets_session_capabilities *capabilities);

void sweets_session_capabilities_detect_at(
	struct sweets_session_capabilities *capabilities,
	const char *systemd_system_dir, const char *runtime_dir,
	const char *path);

struct sweets_session_plan sweets_session_plan_build(bool real_session,
	const struct sweets_session_capabilities *capabilities);

#endif
