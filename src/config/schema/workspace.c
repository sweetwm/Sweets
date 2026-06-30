#include <lauxlib.h>
#include <lua.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>

#include "config/config.h"
#include "config/schema/lua_sections.h"

#define SWEETS_CONFIG_WORKSPACE_MAX 10

static struct sweets_config *upvalue_config(lua_State *lua) {
	return lua_touserdata(lua, lua_upvalueindex(1));
}

static void validate_fields(lua_State *lua, int index, const char *section,
	const char *const allowed[]) {
	index = lua_absindex(lua, index);
	lua_pushnil(lua);
	while (lua_next(lua, index) != 0) {
		if (lua_type(lua, -2) != LUA_TSTRING) {
			luaL_error(
				lua, "%s fields must use string keys", section);
		}
		const char *key = lua_tostring(lua, -2);
		bool known = false;
		for (size_t i = 0; allowed[i] != NULL; i++) {
			if (strcmp(key, allowed[i]) == 0) {
				known = true;
				break;
			}
		}
		if (!known) {
			luaL_error(lua, "unknown %s field '%s'", section, key);
		}
		lua_pop(lua, 1);
	}
}

bool sweets_config_add_workspace(struct sweets_config *config,
	struct sweets_workspace_config workspace) {
	for (size_t i = 0; i < config->workspace_count; i++) {
		if (config->workspaces[i].index == workspace.index) {
			free(config->workspaces[i].monitor_name);
			config->workspaces[i] = workspace;
			return true;
		}
	}
	if (config->workspace_count == config->workspace_capacity) {
		size_t cap = config->workspace_capacity
				     ? config->workspace_capacity * 2
				     : 4;
		struct sweets_workspace_config *grown =
			realloc(config->workspaces, cap * sizeof(*grown));
		if (grown == NULL) {
			return false;
		}
		config->workspaces = grown;
		config->workspace_capacity = cap;
	}
	config->workspaces[config->workspace_count++] = workspace;
	return true;
}

const char *sweets_config_workspace_monitor(
	const struct sweets_config *config, int index) {
	if (config == NULL) {
		return NULL;
	}
	for (size_t i = 0; i < config->workspace_count; i++) {
		if (config->workspaces[i].index == index) {
			return config->workspaces[i].monitor_name;
		}
	}
	return NULL;
}

int sweets_lua_workspace(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
	lua_Integer number = luaL_checkinteger(lua, 1);
	if (number < 1 || number > SWEETS_CONFIG_WORKSPACE_MAX) {
		return luaL_error(
			lua, "workspace number must be between 1 and 10");
	}
	luaL_checktype(lua, 2, LUA_TTABLE);
	const char *const allowed[] = {"monitor", NULL};
	validate_fields(lua, 2, "workspace", allowed);

	int type = lua_getfield(lua, 2, "monitor");
	if (type != LUA_TSTRING) {
		return luaL_error(lua, "workspace monitor must be a string");
	}
	const char *monitor = lua_tostring(lua, -1);

	struct sweets_workspace_config workspace = {
		.index = (int)number - 1,
		.monitor_name = strdup(monitor),
	};
	lua_pop(lua, 1);
	if (workspace.monitor_name == NULL) {
		return luaL_error(lua, "out of memory adding workspace");
	}
	if (!sweets_config_add_workspace(config, workspace)) {
		free(workspace.monitor_name);
		return luaL_error(lua, "out of memory adding workspace");
	}
	return 0;
}
