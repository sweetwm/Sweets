#include <lauxlib.h>
#include <lua.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>

#include "config/config.h"
#include "config/schema/lua_sections.h"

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

static void parse_input_settings(
	lua_State *lua, int index, struct sweets_input_config *settings) {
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
	validate_fields(lua, index, "input", allowed);

	bool value;
	if (get_optional_boolean(lua, index, "tap", &value)) {
		set_optional_bool(&settings->tap, value);
	}
	if (get_optional_boolean(lua, index, "tap_drag", &value)) {
		set_optional_bool(&settings->tap_drag, value);
	}
	if (get_optional_boolean(lua, index, "tap_drag_lock", &value)) {
		set_optional_bool(&settings->tap_drag_lock, value);
	}
	if (get_optional_boolean(lua, index, "natural_scroll", &value)) {
		set_optional_bool(&settings->natural_scroll, value);
	}
	if (get_optional_boolean(lua, index, "left_handed", &value)) {
		set_optional_bool(&settings->left_handed, value);
	}
	if (get_optional_boolean(lua, index, "middle_emulation", &value)) {
		set_optional_bool(&settings->middle_emulation, value);
	}
	if (get_optional_boolean(lua, index, "disable_while_typing", &value)) {
		set_optional_bool(&settings->disable_while_typing, value);
	}

	double speed;
	if (get_optional_number(lua, index, "accel_speed", &speed)) {
		if (speed < -1.0 || speed > 1.0) {
			luaL_error(lua, "accel_speed must be between -1 and 1");
		}
		settings->has_accel_speed = true;
		settings->accel_speed = speed;
	}
	const char *profile = get_optional_string(lua, index, "accel_profile");
	if (profile != NULL) {
		if (strcasecmp(profile, "adaptive") == 0) {
			settings->accel_profile = SWEETS_INPUT_ACCEL_ADAPTIVE;
		} else if (strcasecmp(profile, "flat") == 0) {
			settings->accel_profile = SWEETS_INPUT_ACCEL_FLAT;
		} else {
			luaL_error(lua,
				"invalid accel_profile (use \"adaptive\" or "
				"\"flat\")");
		}
	}
}

static char *dup_selector_name(lua_State *lua, const char *name) {
	if (name[0] == '\0') {
		luaL_error(lua, "input name selector cannot be empty");
	}
	char *owned = strdup(name);
	if (owned == NULL) {
		luaL_error(lua, "out of memory");
	}
	return owned;
}

static struct sweets_input_rule parse_selector(
	lua_State *lua, const char *selector) {
	struct sweets_input_rule rule = {0};
	if (selector[0] == '\0') {
		luaL_error(lua, "input selector cannot be empty");
	}
	if (strcasecmp(selector, "pointer") == 0) {
		rule.match = SWEETS_INPUT_MATCH_POINTER;
		return rule;
	}
	if (strcasecmp(selector, "touchpad") == 0) {
		rule.match = SWEETS_INPUT_MATCH_TOUCHPAD;
		return rule;
	}
	if (strcasecmp(selector, "mouse") == 0) {
		rule.match = SWEETS_INPUT_MATCH_MOUSE;
		return rule;
	}
	if (strncasecmp(selector, "name:", 5) == 0) {
		rule.match = SWEETS_INPUT_MATCH_NAME;
		rule.name = dup_selector_name(lua, selector + 5);
		return rule;
	}
	luaL_error(lua,
		"invalid input selector (use \"pointer\", \"touchpad\", "
		"\"mouse\", or \"name:<substring>\")");
	return rule;
}

int sweets_lua_input(lua_State *lua) {
	struct sweets_config *config = upvalue_config(lua);
	if (lua_type(lua, 1) == LUA_TTABLE) {
		parse_input_settings(lua, 1, &config->input);
		return 0;
	}
	if (lua_type(lua, 1) != LUA_TSTRING) {
		return luaL_error(
			lua, "input expects a table or selector plus table");
	}

	const char *selector = lua_tostring(lua, 1);
	luaL_checktype(lua, 2, LUA_TTABLE);
	struct sweets_input_config settings = {0};
	parse_input_settings(lua, 2, &settings);

	struct sweets_input_rule rule = parse_selector(lua, selector);
	rule.settings = settings;
	if (!sweets_config_add_input_rule(config, rule)) {
		free(rule.name);
		return luaL_error(lua, "out of memory");
	}
	return 0;
}
