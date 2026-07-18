#ifndef SWEETS_CONFIG_LOADER_INTERNAL_H
#define SWEETS_CONFIG_LOADER_INTERNAL_H

#include <lua.h>
#include <stddef.h>

#include "config/config.h"

#define SWEETS_INCLUDE_MAX_DEPTH 16

struct pending_binding {
	char *spec;
	enum sweets_action action;
	char *spawn_command;
	int arg;
};

struct config_loader {
	struct sweets_config *config;
	struct pending_binding *bindings;
	size_t binding_count;
	size_t binding_capacity;

	char **dir_stack;
	size_t dir_depth;
	size_t dir_capacity;
	char **included;
	size_t included_count;
	size_t included_capacity;

	bool (*allocation_allowed)(void *data);
	void *allocation_data;
};

bool sweets_config_loader_enter_root(
	struct config_loader *loader, const char *path);

void sweets_config_loader_leave(struct config_loader *loader);

void sweets_config_loader_include_finish(struct config_loader *loader);

// sweets.include("other.lua"): loads another Lua file into the same state
int sweets_lua_include(lua_State *lua);

#endif
