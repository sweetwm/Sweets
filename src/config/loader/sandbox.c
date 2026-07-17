#include "config/loader/sandbox.h"

#include <lauxlib.h>
#include <lualib.h>
#include <stddef.h>
#include <stdlib.h>

#define SWEETS_LUA_INSTRUCTION_BUDGET 10000000
#define SWEETS_LUA_MEMORY_BUDGET ((size_t)16 * 1024 * 1024)

struct sweets_lua_memory {
	size_t used;
};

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

static void *budget_alloc(
	void *data, void *ptr, size_t old_size, size_t new_size) {
	struct sweets_lua_memory *memory = data;
	if (new_size == 0) {
		free(ptr);
		if (ptr != NULL) {
			memory->used = old_size <= memory->used
					       ? memory->used - old_size
					       : 0;
		}
		return NULL;
	}

	if (ptr == NULL) {
		if (memory->used > SWEETS_LUA_MEMORY_BUDGET ||
			new_size > SWEETS_LUA_MEMORY_BUDGET - memory->used) {
			return NULL;
		}
		void *allocated = malloc(new_size);
		if (allocated != NULL) {
			memory->used += new_size;
		}
		return allocated;
	}

	if (new_size > old_size) {
		size_t growth = new_size - old_size;
		if (memory->used > SWEETS_LUA_MEMORY_BUDGET ||
			growth > SWEETS_LUA_MEMORY_BUDGET - memory->used) {
			return NULL;
		}
	}

	void *allocated = realloc(ptr, new_size);
	if (allocated == NULL) {
		return NULL;
	}
	if (new_size > old_size) {
		memory->used += new_size - old_size;
	} else {
		memory->used -= old_size - new_size;
	}
	return allocated;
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

static int install_sandbox(lua_State *lua) {
	for (const luaL_Reg *lib = sandbox_libs; lib->func != NULL; lib++) {
		luaL_requiref(lua, lib->name, lib->func, 1);
		lua_pop(lua, 1);
	}
	// Resource-limit errors must always reach the top-level loader
	drop_global(lua, "pcall");
	drop_global(lua, "xpcall");
	// File includes go through sweets.include, never raw Lua loaders
	drop_global(lua, "dofile");
	drop_global(lua, "loadfile");
	drop_global(lua, "load");
	open_reduced_os(lua);
	lua_sethook(
		lua, budget_hook, LUA_MASKCOUNT, SWEETS_LUA_INSTRUCTION_BUDGET);
	return 0;
}

lua_State *sweets_lua_sandbox_create(void) {
	struct sweets_lua_memory *memory = calloc(1, sizeof(*memory));
	if (memory == NULL) {
		return NULL;
	}

	lua_State *lua = lua_newstate(budget_alloc, memory);
	if (lua == NULL) {
		free(memory);
		return NULL;
	}
	lua_pushcfunction(lua, install_sandbox);
	if (lua_pcall(lua, 0, 0, 0) != LUA_OK) {
		sweets_lua_sandbox_destroy(lua);
		return NULL;
	}
	return lua;
}

void sweets_lua_sandbox_destroy(lua_State *lua) {
	if (lua == NULL) {
		return;
	}
	void *data = NULL;
	lua_getallocf(lua, &data);
	lua_close(lua);
	free(data);
}
