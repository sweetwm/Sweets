#ifndef SWEETS_CONFIG_SCHEMA_COMMON_H
#define SWEETS_CONFIG_SCHEMA_COMMON_H

#include <lua.h>
#include <stdbool.h>

struct sweets_config;

struct sweets_config *sweets_schema_config(lua_State *lua);

void sweets_schema_validate_fields(lua_State *lua, int index,
	const char *section, const char *const allowed[]);

bool sweets_schema_optional_integer(
	lua_State *lua, int index, const char *field, int *value);
bool sweets_schema_optional_number(
	lua_State *lua, int index, const char *field, double *value);
const char *sweets_schema_optional_string(
	lua_State *lua, int index, const char *field);
bool sweets_schema_optional_boolean(
	lua_State *lua, int index, const char *field, bool *value);

#endif
