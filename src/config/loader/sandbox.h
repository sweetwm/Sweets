#ifndef SWEETS_CONFIG_LOADER_SANDBOX_H
#define SWEETS_CONFIG_LOADER_SANDBOX_H

#include <lua.h>

lua_State *sweets_lua_sandbox_create(void);

void sweets_lua_sandbox_destroy(lua_State *lua);

#endif
