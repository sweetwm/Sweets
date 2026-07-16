#include <lauxlib.h>
#include <lua.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>

#include "config/config.h"
#include "config/schema/common.h"
#include "config/schema/lua_sections.h"

#define SWEETS_MAX_CURSOR_SIZE 256
#define SWEETS_MAX_REPEAT_RATE 1000
#define SWEETS_MAX_REPEAT_DELAY 10000

static bool set_keyboard_name(lua_State *lua, int index, const char *field,
	char **destination, bool allow_empty) {
	int type = lua_getfield(lua, index, field);
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return true;
	}
	if (type != LUA_TSTRING) {
		luaL_error(lua, "%s must be a string", field);
	}
	size_t length = 0;
	const char *value = lua_tolstring(lua, -1, &length);
	if ((!allow_empty && length == 0) ||
		memchr(value, '\0', length) != NULL) {
		luaL_error(lua, "%s must be a non-empty string", field);
	}
	char *owned = strndup(value, length);
	lua_pop(lua, 1);
	if (owned == NULL) {
		luaL_error(lua, "out of memory setting keyboard %s", field);
	}
	free(*destination);
	*destination = owned;
	return true;
}

int sweets_lua_keyboard(lua_State *lua) {
	struct sweets_config *config = sweets_schema_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"numlock", "repeat_rate", "repeat_delay",
		"rules", "model", "layout", "variant", "options", NULL};
	sweets_schema_validate_fields(lua, 1, "keyboard", allowed);

	bool numlock;
	if (sweets_schema_optional_boolean(lua, 1, "numlock", &numlock)) {
		config->keyboard_numlock = numlock;
	}
	int rate;
	if (sweets_schema_optional_integer(lua, 1, "repeat_rate", &rate)) {
		if (rate < 0 || rate > SWEETS_MAX_REPEAT_RATE) {
			return luaL_error(lua,
				"repeat_rate must be between 0 and %d",
				SWEETS_MAX_REPEAT_RATE);
		}
		config->keyboard_repeat_rate = rate;
	}
	int delay;
	if (sweets_schema_optional_integer(lua, 1, "repeat_delay", &delay)) {
		if (delay < 0 || delay > SWEETS_MAX_REPEAT_DELAY) {
			return luaL_error(lua,
				"repeat_delay must be between 0 and %d",
				SWEETS_MAX_REPEAT_DELAY);
		}
		config->keyboard_repeat_delay = delay;
	}
	set_keyboard_name(lua, 1, "rules", &config->keyboard_rules, false);
	set_keyboard_name(lua, 1, "model", &config->keyboard_model, false);
	set_keyboard_name(lua, 1, "layout", &config->keyboard_layout, false);
	set_keyboard_name(lua, 1, "variant", &config->keyboard_variant, true);
	set_keyboard_name(lua, 1, "options", &config->keyboard_options, true);
	return 0;
}

int sweets_lua_cursor(lua_State *lua) {
	struct sweets_config *config = sweets_schema_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"size", "theme", NULL};
	sweets_schema_validate_fields(lua, 1, "cursor", allowed);

	int size;
	if (sweets_schema_optional_integer(lua, 1, "size", &size)) {
		if (size < 1 || size > SWEETS_MAX_CURSOR_SIZE) {
			return luaL_error(lua,
				"cursor size must be between 1 and %d",
				SWEETS_MAX_CURSOR_SIZE);
		}
		config->cursor_size = size;
	}
	const char *theme = sweets_schema_optional_string(lua, 1, "theme");
	if (theme != NULL) {
		char *owned = strdup(theme);
		if (owned == NULL) {
			return luaL_error(
				lua, "out of memory setting cursor theme");
		}
		free(config->cursor_theme);
		config->cursor_theme = owned;
	}
	return 0;
}

int sweets_lua_pointer(lua_State *lua) {
	struct sweets_config *config = sweets_schema_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {
		"follow_focus",
		"follow_focus_restore",
		"follow_workspace",
		"follow_new_window",
		"hide_when_following",
		NULL,
	};
	sweets_schema_validate_fields(lua, 1, "pointer", allowed);

	bool value;
	if (sweets_schema_optional_boolean(lua, 1, "follow_focus", &value)) {
		config->pointer_follow_focus = value;
	}
	if (sweets_schema_optional_boolean(
		    lua, 1, "follow_focus_restore", &value)) {
		config->pointer_follow_focus_restore = value;
	}
	if (sweets_schema_optional_boolean(
		    lua, 1, "follow_workspace", &value)) {
		config->pointer_follow_workspace = value;
	}
	if (sweets_schema_optional_boolean(
		    lua, 1, "follow_new_window", &value)) {
		config->pointer_follow_new_window = value;
	}
	if (sweets_schema_optional_boolean(
		    lua, 1, "hide_when_following", &value)) {
		config->pointer_hide_when_following = value;
	}
	return 0;
}
