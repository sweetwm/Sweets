#include <lauxlib.h>
#include <lua.h>
#include <stdbool.h>
#include <string.h>
#include <strings.h>

#include "config/config.h"
#include "config/lua_sections.h"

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

static bool get_optional_boolean(
	lua_State *lua, int index, const char *field, bool *value) {
	int type = lua_getfield(lua, index, field);
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return false;
	}
	if (type != LUA_TBOOLEAN) {
		luaL_error(lua, "%s must be a boolean", field);
	}
	*value = lua_toboolean(lua, -1);
	lua_pop(lua, 1);
	return true;
}

static bool get_optional_number(
	lua_State *lua, int index, const char *field, double *value) {
	int type = lua_getfield(lua, index, field);
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return false;
	}
	if (!lua_isnumber(lua, -1)) {
		luaL_error(lua, "%s must be a number", field);
	}
	*value = lua_tonumber(lua, -1);
	lua_pop(lua, 1);
	return true;
}

static const char *get_optional_string(
	lua_State *lua, int index, const char *field) {
	int type = lua_getfield(lua, index, field);
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return NULL;
	}
	if (type != LUA_TSTRING) {
		luaL_error(lua, "%s must be a string", field);
	}
	const char *value = lua_tostring(lua, -1);
	lua_pop(lua, 1);
	return value;
}

static void set_optional_bool(struct sweets_optional_bool *target, bool value) {
	target->configured = true;
	target->value = value;
}

int sweets_lua_input(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {
		"tap",
		"tap_drag",
		"tap_drag_lock",
		"natural_scroll",
		"left_handed",
		"middle_emulation",
		"disable_while_typing",
		"accel_speed",
		"accel_profile",
		NULL,
	};
	validate_fields(lua, 1, "input", allowed);

	bool value;
	if (get_optional_boolean(lua, 1, "tap", &value)) {
		set_optional_bool(&config->input.tap, value);
	}
	if (get_optional_boolean(lua, 1, "tap_drag", &value)) {
		set_optional_bool(&config->input.tap_drag, value);
	}
	if (get_optional_boolean(lua, 1, "tap_drag_lock", &value)) {
		set_optional_bool(&config->input.tap_drag_lock, value);
	}
	if (get_optional_boolean(lua, 1, "natural_scroll", &value)) {
		set_optional_bool(&config->input.natural_scroll, value);
	}
	if (get_optional_boolean(lua, 1, "left_handed", &value)) {
		set_optional_bool(&config->input.left_handed, value);
	}
	if (get_optional_boolean(lua, 1, "middle_emulation", &value)) {
		set_optional_bool(&config->input.middle_emulation, value);
	}
	if (get_optional_boolean(lua, 1, "disable_while_typing", &value)) {
		set_optional_bool(&config->input.disable_while_typing, value);
	}

	double speed;
	if (get_optional_number(lua, 1, "accel_speed", &speed)) {
		if (speed < -1.0 || speed > 1.0) {
			return luaL_error(
				lua, "accel_speed must be between -1 and 1");
		}
		config->input.has_accel_speed = true;
		config->input.accel_speed = speed;
	}
	const char *profile = get_optional_string(lua, 1, "accel_profile");
	if (profile != NULL) {
		if (strcasecmp(profile, "adaptive") == 0) {
			config->input.accel_profile =
				SWEETS_INPUT_ACCEL_ADAPTIVE;
		} else if (strcasecmp(profile, "flat") == 0) {
			config->input.accel_profile = SWEETS_INPUT_ACCEL_FLAT;
		} else {
			return luaL_error(lua,
				"invalid accel_profile (use \"adaptive\" or "
				"\"flat\")");
		}
	}
	return 0;
}
