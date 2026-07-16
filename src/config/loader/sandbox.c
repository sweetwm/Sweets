#include "config/loader/sandbox.h"

#include <lauxlib.h>
#include <lualib.h>
#include <stddef.h>

#define SWEETS_LUA_INSTRUCTION_BUDGET 10000000

static const luaL_Reg sandbox_libs[] = {
	{LUA_GNAME, luaopen_base},
	{LUA_STRLIBNAME, luaopen_string},
	{LUA_TABLIBNAME, luaopen_table},
	{LUA_MATHLIBNAME, luaopen_math},
	{LUA_UTF8LIBNAME, luaopen_utf8},
	{NULL, NULL},
};

// os fields safe for config, read-only environment and time
static const char *const os_allowed[] = {
	"getenv",
	"time",
	"date",
	"clock",
	"difftime",
	NULL,
};

static void drop_global(lua_State *lua, const char *name) {
	lua_pushnil(lua);
	lua_setglobal(lua, name);
}

static void open_reduced_os(lua_State *lua) {
	luaL_requiref(lua, LUA_OSLIBNAME, luaopen_os, 0);
	lua_createtable(lua, 0, 5);
	for (size_t i = 0; os_allowed[i] != NULL; i++) {
		lua_getfield(lua, -2, os_allowed[i]);
		lua_setfield(lua, -2, os_allowed[i]);
	}
	lua_setglobal(lua, "os");
	lua_pop(lua, 1);
}

static void budget_hook(lua_State *lua, lua_Debug *ar) {
	(void)ar;
	// Disarm so the error path cannot re-enter the hook
	lua_sethook(lua, NULL, 0, 0);
	luaL_error(lua, "config ran too long (possible infinite loop)");
}

void sweets_lua_sandbox_install(lua_State *lua) {
	for (const luaL_Reg *lib = sandbox_libs; lib->func != NULL; lib++) {
		luaL_requiref(lua, lib->name, lib->func, 1);
		lua_pop(lua, 1);
	}
	// File includes go through sweets.include, never raw Lua loaders
	drop_global(lua, "dofile");
	drop_global(lua, "loadfile");
	drop_global(lua, "load");
	open_reduced_os(lua);
	lua_sethook(
		lua, budget_hook, LUA_MASKCOUNT, SWEETS_LUA_INSTRUCTION_BUDGET);
}
