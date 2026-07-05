#ifndef SWEETS_ACTION_H
#define SWEETS_ACTION_H

#include "config/config.h"

struct sweets_compositor;

// Run a single window-manager action
void sweets_action_run(struct sweets_compositor *compositor,
	enum sweets_action action, int arg, const char *spawn_command);

#endif
