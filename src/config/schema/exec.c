#include <lauxlib.h>
#include <lua.h>
#include <stdlib.h>
#include <string.h>

#include "config/config.h"
#include "config/schema/lua_sections.h"

// sweets.exec_once("waybar")
int sweets_lua_exec_once(lua_State *lua) {
	if (lua_type(lua, 1) != LUA_TSTRING) {
		return luaL_error(lua, "startup command must be a string");
	}

	size_t length;
	const char *value = lua_tolstring(lua, 1, &length);
	if (length == 0 || memchr(value, '\0', length) != NULL) {
		return luaL_error(lua,
			"startup command must not be empty or contain NUL");
	}

	struct sweets_config *config = lua_touserdata(lua, lua_upvalueindex(1));
	struct sweets_startup_command command = {
		.command = strdup(value),
	};
	if (command.command == NULL) {
		return luaL_error(lua, "out of memory adding startup command");
	}
	if (!sweets_config_add_startup_command(config, command)) {
		free(command.command);
		return luaL_error(lua, "out of memory adding startup command");
	}
	return 0;
}
