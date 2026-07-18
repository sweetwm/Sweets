#include "config/schema/common.h"

#include <lauxlib.h>
#include <limits.h>
#include <math.h>
#include <string.h>

struct sweets_config *sweets_schema_config(lua_State *lua) {
	return lua_touserdata(lua, lua_upvalueindex(1));
}

void sweets_schema_validate_fields(lua_State *lua, int index,
	const char *section, const char *const allowed[]) {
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

bool sweets_schema_optional_integer(
	lua_State *lua, int index, const char *field, int *value) {
	int type = lua_getfield(lua, index, field);
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return false;
	}
	if (!lua_isinteger(lua, -1)) {
		luaL_error(lua, "%s must be an integer", field);
	}
	lua_Integer integer = lua_tointeger(lua, -1);
	if (integer < INT_MIN || integer > INT_MAX) {
		luaL_error(lua, "%s is out of range", field);
	}
	*value = (int)integer;
	lua_pop(lua, 1);
	return true;
}

bool sweets_schema_optional_number(
	lua_State *lua, int index, const char *field, double *value) {
	int type = lua_getfield(lua, index, field);
	if (type == LUA_TNIL) {
		lua_pop(lua, 1);
		return false;
	}
	*value = sweets_schema_check_finite_number(lua, -1, field);
	lua_pop(lua, 1);
	return true;
}

double sweets_schema_check_finite_number(
	lua_State *lua, int index, const char *field) {
	if (!lua_isnumber(lua, index)) {
		luaL_error(lua, "%s must be a number", field);
	}
	double value = lua_tonumber(lua, index);
	if (!isfinite(value)) {
		luaL_error(lua, "%s must be a finite number", field);
	}
	return value;
}

const char *sweets_schema_optional_string(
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

bool sweets_schema_optional_boolean(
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

static int hex_nibble(char c) {
	if (c >= '0' && c <= '9') {
		return c - '0';
	}
	if (c >= 'a' && c <= 'f') {
		return c - 'a' + 10;
	}
	if (c >= 'A' && c <= 'F') {
		return c - 'A' + 10;
	}
	return -1;
}

bool sweets_schema_parse_color(const char *hex, float out[4]) {
	if (hex == NULL) {
		return false;
	}
	if (hex[0] == '#') {
		hex++;
	}
	size_t len = strlen(hex);
	if (len != 6 && len != 8) {
		return false;
	}
	unsigned int channels[4] = {0, 0, 0, 255};
	for (size_t i = 0; i < len; i += 2) {
		int hi = hex_nibble(hex[i]);
		int lo = hex_nibble(hex[i + 1]);
		if (hi < 0 || lo < 0) {
			return false;
		}
		channels[i / 2] = (unsigned int)(hi * 16 + lo);
	}
	for (int i = 0; i < 4; i++) {
		out[i] = (float)channels[i] / 255.0f;
	}
	return true;
}
