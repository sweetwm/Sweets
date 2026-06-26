#ifndef SWEETS_SESSION_LOCK_H
#define SWEETS_SESSION_LOCK_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_output;
struct sweets_session_lock;
struct wl_global;

bool sweets_session_lock_init(struct sweets_compositor *compositor);

// The session-lock manager's Wayland global, or NULL if unavailable
struct wl_global *sweets_session_lock_global(
	const struct sweets_compositor *compositor);

void sweets_session_lock_finish(struct sweets_session_lock *lock);

bool sweets_session_lock_active(const struct sweets_compositor *compositor);

bool sweets_session_lock_add_output(
	struct sweets_compositor *compositor, struct sweets_output *output);

void sweets_session_lock_remove_output(
	struct sweets_compositor *compositor, struct sweets_output *output);

void sweets_session_lock_reconfigure_output(
	struct sweets_compositor *compositor, struct sweets_output *output);

#endif
