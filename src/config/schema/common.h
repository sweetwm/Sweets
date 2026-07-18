#ifndef SWEETS_CONFIG_SCHEMA_COMMON_H
#define SWEETS_CONFIG_SCHEMA_COMMON_H

#include <lua.h>
#include <stdbool.h>

// Shared validation bound for gap-like pixel fields
#define SWEETS_MAX_GAP 4096

struct sweets_config;

struct sweets_config *sweets_schema_config(lua_State *lua);

void sweets_schema_validate_fields(lua_State *lua, int index,
	const char *section, const char *const allowed[]);

bool sweets_schema_optional_integer(
	lua_State *lua, int index, const char *field, int *value);
double sweets_schema_check_finite_number(
	lua_State *lua, int index, const char *field);
bool sweets_schema_optional_number(
	lua_State *lua, int index, const char *field, double *value);
const char *sweets_schema_optional_string(
	lua_State *lua, int index, const char *field);
bool sweets_schema_optional_boolean(
	lua_State *lua, int index, const char *field, bool *value);

// #RRGGBB or #RRGGBBAA (leading '#' optional) into premultipliable RGBA
bool sweets_schema_parse_color(const char *hex, float out[4]);

#endif
