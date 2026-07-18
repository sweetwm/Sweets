// realpath() needs the XSI/default feature set, not just _POSIX_C_SOURCE
#define _DEFAULT_SOURCE // NOLINT(bugprone-reserved-identifier)

#include <errno.h>
#include <lauxlib.h>
#include <limits.h>
#include <lua.h>
#include <stdlib.h>
#include <string.h>

#include "config/loader/loader_internal.h"
#include "config/model/internal.h"

static bool loader_allows_allocation(struct config_loader *loader) {
	return loader->allocation_allowed == NULL ||
	       loader->allocation_allowed(loader->allocation_data);
}

static void *loader_malloc(struct config_loader *loader, size_t size) {
	if (!loader_allows_allocation(loader)) {
		return NULL;
	}
	return malloc(size);
}

static void *loader_realloc(
	struct config_loader *loader, void *ptr, size_t size) {
	if (!loader_allows_allocation(loader)) {
		return NULL;
	}
	return realloc(ptr, size);
}

static char *dir_copy(struct config_loader *loader, const char *path) {
	const char *slash = strrchr(path, '/');
	if (slash == NULL) {
		char *dir = loader_malloc(loader, 2);
		if (dir != NULL) {
			memcpy(dir, ".", 2);
		}
		return dir;
	}
	size_t len = slash == path ? 1 : (size_t)(slash - path);
	char *dir = loader_malloc(loader, len + 1);
	if (dir == NULL) {
		return NULL;
	}
	memcpy(dir, path, len);
	dir[len] = '\0';
	return dir;
}

static const char *loader_current_dir(struct config_loader *loader) {
	if (loader->dir_depth == 0) {
		return NULL;
	}
	return loader->dir_stack[loader->dir_depth - 1];
}

static bool loader_already_included(
	struct config_loader *loader, const char *canonical) {
	for (size_t i = 0; i < loader->included_count; i++) {
		if (strcmp(loader->included[i], canonical) == 0) {
			return true;
		}
	}
	return false;
}

static bool grow_str_array(struct config_loader *loader, char ***array,
	size_t *capacity, size_t count) {
	if (count < *capacity) {
		return true;
	}
	size_t cap = *capacity ? *capacity * 2 : 8;
	char **grown = (char **)loader_realloc(
		loader, (void *)*array, cap * sizeof(*grown));
	if (grown == NULL) {
		return false;
	}
	*array = grown;
	*capacity = cap;
	return true;
}

// Consumes canonical only after every fallible step succeeds
static bool loader_push_file(struct config_loader *loader, char *canonical) {
	if (!grow_str_array(loader, &loader->included,
		    &loader->included_capacity, loader->included_count) ||
		!grow_str_array(loader, &loader->dir_stack,
			&loader->dir_capacity, loader->dir_depth)) {
		return false;
	}

	char *dir = dir_copy(loader, canonical);
	if (dir == NULL) {
		return false;
	}
	if (canonical[0] != '\0' &&
		!sweets_config_add_source_checked(loader->config, canonical,
			loader->allocation_allowed, loader->allocation_data)) {
		free(dir);
		return false;
	}
	loader->included[loader->included_count++] = canonical;
	loader->dir_stack[loader->dir_depth++] = dir;
	return true;
}

void sweets_config_loader_leave(struct config_loader *loader) {
	if (loader->dir_depth == 0) {
		return;
	}
	free(loader->dir_stack[--loader->dir_depth]);
}

void sweets_config_loader_include_finish(struct config_loader *loader) {
	for (size_t i = 0; i < loader->dir_depth; i++) {
		free(loader->dir_stack[i]);
	}
	free((void *)loader->dir_stack);
	loader->dir_stack = NULL;
	loader->dir_depth = 0;
	loader->dir_capacity = 0;

	for (size_t i = 0; i < loader->included_count; i++) {
		free(loader->included[i]);
	}
	free((void *)loader->included);
	loader->included = NULL;
	loader->included_count = 0;
	loader->included_capacity = 0;
}

bool sweets_config_loader_enter_root(
	struct config_loader *loader, const char *path) {
	char *canonical = realpath(path, NULL);
	if (canonical == NULL) {
		return false;
	}
	if (loader_already_included(loader, canonical)) {
		free(canonical);
		// treat a repeat root as an empty push so leave() stays
		// balanced
		char *empty = strdup("");
		if (empty == NULL || !loader_push_file(loader, empty)) {
			free(empty);
			return false;
		}
		return true;
	}
	if (!loader_push_file(loader, canonical)) {
		free(canonical);
		return false;
	}
	return true;
}

static char *resolve_candidate(struct config_loader *loader, const char *arg) {
	if (arg[0] == '~' && (arg[1] == '/' || arg[1] == '\0')) {
		const char *home = getenv("HOME");
		if (home == NULL || home[0] == '\0') {
			return NULL;
		}
		size_t len = strlen(home) + strlen(arg);
		char *out = malloc(len + 1);
		if (out == NULL) {
			return NULL;
		}
		snprintf(out, len + 1, "%s%s", home, arg + 1);
		return out;
	}
	if (arg[0] == '/') {
		return strdup(arg);
	}

	const char *dir = loader_current_dir(loader);
	if (dir == NULL) {
		return NULL;
	}
	size_t len = strlen(dir) + 1 + strlen(arg);
	char *out = malloc(len + 1);
	if (out == NULL) {
		return NULL;
	}
	snprintf(out, len + 1, "%s/%s", dir, arg);
	return out;
}

int sweets_lua_include(lua_State *lua) {
	struct config_loader *loader = lua_touserdata(lua, lua_upvalueindex(1));
	const char *arg = luaL_checkstring(lua, 1);

	if (loader->dir_depth >= SWEETS_INCLUDE_MAX_DEPTH) {
		return luaL_error(lua,
			"include nesting too deep (max %d) at '%s'",
			SWEETS_INCLUDE_MAX_DEPTH, arg);
	}

	char *candidate = resolve_candidate(loader, arg);
	if (candidate == NULL) {
		return luaL_error(lua, "cannot resolve include path '%s'", arg);
	}
	char *canonical = realpath(candidate, NULL);
	int saved = errno;
	free(candidate);
	if (canonical == NULL) {
		return luaL_error(lua, "cannot open include '%s': %s", arg,
			strerror(saved));
	}

	if (loader_already_included(loader, canonical)) {
		free(canonical);
		return 0; // idempotent: already pulled in
	}
	if (!loader_push_file(loader, canonical)) {
		free(canonical);
		return luaL_error(lua, "out of memory including '%s'", arg);
	}

	int status = luaL_loadfile(lua, canonical);
	if (status == LUA_OK) {
		status = lua_pcall(lua, 0, 0, 0);
	}
	sweets_config_loader_leave(loader);
	if (status != LUA_OK) {
		return lua_error(lua); // re-raise with the included file:line
	}
	return 0;
}
