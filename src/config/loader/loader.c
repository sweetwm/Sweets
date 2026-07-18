#include <lauxlib.h>
#include <limits.h>
#include <lua.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <unistd.h>
#include <wlr/util/log.h>
#include <xkbcommon/xkbcommon.h>

#include "config/binding.h"
#include "config/config.h"
#include "config/loader/loader_internal.h"
#include "config/loader/sandbox.h"
#include "config/model/internal.h"
#include "config/schema/lua_sections.h"

#ifndef SWEETS_SYSTEM_CONFIG_PATH
#define SWEETS_SYSTEM_CONFIG_PATH "/usr/share/sweets/sweets.lua"
#endif

static void pending_binding_finish(struct pending_binding *binding) {
	free(binding->spec);
	free(binding->spawn_command);
	binding->spec = NULL;
	binding->spawn_command = NULL;
}

static void loader_finish(struct config_loader *loader) {
	for (size_t i = 0; i < loader->binding_count; i++) {
		pending_binding_finish(&loader->bindings[i]);
	}
	free(loader->bindings);
	loader->bindings = NULL;
	loader->binding_count = 0;
	loader->binding_capacity = 0;
	sweets_config_loader_include_finish(loader);
}

static bool loader_add_binding(
	struct config_loader *loader, struct pending_binding binding) {
	if (loader->binding_count == loader->binding_capacity) {
		size_t cap = loader->binding_capacity
				     ? loader->binding_capacity * 2
				     : 16;
		struct pending_binding *grown =
			realloc(loader->bindings, cap * sizeof(*grown));
		if (grown == NULL) {
			pending_binding_finish(&binding);
			return false;
		}
		loader->bindings = grown;
		loader->binding_capacity = cap;
	}
	loader->bindings[loader->binding_count++] = binding;
	return true;
}

static bool add_binding(
	struct sweets_config *config, struct sweets_keybinding binding) {
	if (!sweets_config_add_binding(config, binding)) {
		free(binding.sequence);
		free(binding.spawn_command);
		return false;
	}
	return true;
}

static struct config_loader *upvalue_loader(lua_State *lua) {
	return lua_touserdata(lua, lua_upvalueindex(1));
}

// sweets.bind("MOD+Return", "spawn", "foot")
static int l_bind(lua_State *lua) {
	struct config_loader *loader = upvalue_loader(lua);
	const char *spec = luaL_checkstring(lua, 1);
	const char *action_name = luaL_checkstring(lua, 2);

	enum sweets_action action = sweets_action_from_name(action_name);
	if (action == SWEETS_ACTION_NONE) {
		return luaL_error(lua, "unknown action '%s'", action_name);
	}

	struct pending_binding binding = {
		.spec = strdup(spec),
		.action = action,
	};
	if (binding.spec == NULL) {
		return luaL_error(lua, "out of memory adding binding");
	}

	if (action == SWEETS_ACTION_SPAWN) {
		binding.spawn_command = strdup(luaL_checkstring(lua, 3));
		if (binding.spawn_command == NULL) {
			pending_binding_finish(&binding);
			return luaL_error(lua, "out of memory adding binding");
		}
	} else if (action == SWEETS_ACTION_WORKSPACE_SWITCH ||
		   action == SWEETS_ACTION_WORKSPACE_MOVE) {
		binding.arg = (int)luaL_checkinteger(lua, 3) - 1;
	} else if (action == SWEETS_ACTION_LAYOUT_SET) {
		enum sweets_layout_kind kind;
		if (!sweets_layout_kind_from_name(
			    luaL_checkstring(lua, 3), &kind)) {
			pending_binding_finish(&binding);
			return luaL_error(lua, "unknown layout '%s'",
				luaL_checkstring(lua, 3));
		}
		binding.arg = (int)kind;
	} else if (action == SWEETS_ACTION_LAYOUT_CYCLE ||
		   action == SWEETS_ACTION_TAB_CYCLE ||
		   action == SWEETS_ACTION_TAB_MOVE) {
		binding.arg = 1; // forward by default
		if (!lua_isnoneornil(lua, 3)) {
			const char *dir = luaL_checkstring(lua, 3);
			if (strcasecmp(dir, "prev") == 0 ||
				strcasecmp(dir, "previous") == 0 ||
				strcasecmp(dir, "backward") == 0) {
				binding.arg = -1;
			} else if (strcasecmp(dir, "next") != 0 &&
				   strcasecmp(dir, "forward") != 0) {
				pending_binding_finish(&binding);
				return luaL_error(lua,
					"%s direction must be \"next\" or "
					"\"prev\"",
					action_name);
			}
		}
	} else if (action == SWEETS_ACTION_MASTER_POSITION_SET) {
		enum sweets_master_position pos;
		if (!sweets_master_position_from_name(
			    luaL_checkstring(lua, 3), &pos)) {
			pending_binding_finish(&binding);
			return luaL_error(lua, "unknown master position '%s'",
				luaL_checkstring(lua, 3));
		}
		binding.arg = (int)pos;
	}

	if (!loader_add_binding(loader, binding)) {
		return luaL_error(lua, "out of memory adding binding");
	}
	return 0;
}

// sweets.bindswitch("lid:closed", "veila")
static int l_bindswitch(lua_State *lua) {
	struct config_loader *loader = upvalue_loader(lua);
	if (lua_type(lua, 1) != LUA_TSTRING) {
		return luaL_error(lua, "switch selector must be a string");
	}
	if (lua_type(lua, 2) != LUA_TSTRING) {
		return luaL_error(lua, "switch command must be a string");
	}
	const char *spec = lua_tostring(lua, 1);
	struct sweets_switch_binding binding = {
		.command = strdup(lua_tostring(lua, 2)),
	};
	if (binding.command == NULL) {
		return luaL_error(lua, "out of memory adding switch binding");
	}
	if (!sweets_switch_binding_parse(
		    spec, &binding.type, &binding.enabled)) {
		free(binding.command);
		return luaL_error(lua,
			"invalid switch binding '%s' (use lid:closed, "
			"lid:open, "
			"tablet_mode:on/off, or keypad_slide:on/off)",
			spec);
	}
	if (!sweets_config_add_switch_binding(loader->config, binding)) {
		free(binding.command);
		return luaL_error(lua, "out of memory adding switch binding");
	}
	return 0;
}

static bool finalize_bindings(struct config_loader *loader) {
	struct sweets_config *config = loader->config;
	for (size_t i = 0; i < loader->binding_count; i++) {
		struct pending_binding *pending = &loader->bindings[i];
		struct sweets_keybinding binding = {
			.action = pending->action,
			.spawn_command = pending->spawn_command,
			.arg = pending->arg,
		};
		if (!sweets_binding_parse_sequence(pending->spec,
			    config->mod_key, &binding.sequence,
			    &binding.sequence_length)) {
			wlr_log(WLR_ERROR, "invalid binding '%s'",
				pending->spec);
			return false;
		}
		pending->spawn_command = NULL;
		if (!add_binding(config, binding)) {
			wlr_log(WLR_ERROR,
				"failed to add binding '%s' (out of memory or "
				"ambiguous key sequence)",
				pending->spec);
			return false;
		}
	}
	return true;
}

static void set_config_api(lua_State *lua, const char *name, lua_CFunction fn,
	struct sweets_config *config) {
	lua_pushlightuserdata(lua, config);
	lua_pushcclosure(lua, fn, 1);
	lua_setfield(lua, -2, name);
}

static void register_api(lua_State *lua, struct config_loader *loader) {
	lua_newtable(lua);
	set_config_api(lua, "general", sweets_lua_general, loader->config);
	set_config_api(
		lua, "animations", sweets_lua_animations, loader->config);
	set_config_api(lua, "special", sweets_lua_special, loader->config);
	set_config_api(lua, "layout", sweets_lua_layout, loader->config);
	set_config_api(lua, "gaps", sweets_lua_gaps, loader->config);
	set_config_api(lua, "border", sweets_lua_border, loader->config);
	set_config_api(lua, "tabbar", sweets_lua_tabbar, loader->config);
	set_config_api(lua, "notify", sweets_lua_notify, loader->config);
	set_config_api(lua, "keyboard", sweets_lua_keyboard, loader->config);
	set_config_api(lua, "cursor", sweets_lua_cursor, loader->config);
	set_config_api(lua, "pointer", sweets_lua_pointer, loader->config);
	set_config_api(lua, "input", sweets_lua_input, loader->config);
	set_config_api(lua, "monitor", sweets_lua_monitor, loader->config);
	set_config_api(lua, "workspace", sweets_lua_workspace, loader->config);
	set_config_api(lua, "env", sweets_lua_env, loader->config);
	set_config_api(lua, "exec_once", sweets_lua_exec_once, loader->config);
	set_config_api(lua, "rule", sweets_lua_rule, loader->config);
	lua_pushlightuserdata(lua, loader);
	lua_pushcclosure(lua, l_bind, 1);
	lua_setfield(lua, -2, "bind");
	lua_pushlightuserdata(lua, loader);
	lua_pushcclosure(lua, l_bindswitch, 1);
	lua_setfield(lua, -2, "bindswitch");
	lua_pushlightuserdata(lua, loader);
	lua_pushcclosure(lua, sweets_lua_include, 1);
	lua_setfield(lua, -2, "include");
	lua_setglobal(lua, "sweets");
}

const char *sweets_config_system_path(void) {
	return SWEETS_SYSTEM_CONFIG_PATH;
}

bool sweets_config_user_path(char *buf, size_t len) {
	const char *xdg = getenv("XDG_CONFIG_HOME");
	if (xdg != NULL && xdg[0] != '\0') {
		return snprintf(buf, len, "%s/sweets/sweets.lua", xdg) <
		       (int)len;
	}
	const char *home = getenv("HOME");
	if (home != NULL && home[0] != '\0') {
		return snprintf(buf, len, "%s/.config/sweets/sweets.lua",
			       home) < (int)len;
	}
	return false;
}

static bool load_lua_file(struct config_loader *loader, const char *path,
	struct sweets_config_error *error) {
	lua_State *lua = sweets_lua_sandbox_create();
	if (lua == NULL) {
		sweets_config_error_set(
			error, NULL, "out of memory loading Lua");
		return false;
	}
	register_api(lua, loader);

	// track the file dir so relative includes resolve against it
	if (!sweets_config_loader_enter_root(loader, path)) {
		wlr_log(WLR_ERROR, "cannot resolve config path %s", path);
		sweets_config_error_set(
			error, path, "cannot resolve config path");
		sweets_lua_sandbox_destroy(lua);
		return false;
	}

	bool ok = luaL_dofile(lua, path) == LUA_OK;
	if (!ok) {
		const char *message = lua_tostring(lua, -1);
		wlr_log(WLR_ERROR, "config error in %s: %s", path, message);
		sweets_config_error_set(error, path, message);
	}
	sweets_config_loader_leave(loader);
	sweets_lua_sandbox_destroy(lua);
	return ok;
}

static bool ensure_emergency_bindings(struct sweets_config *config) {
	if (config->binding_count > 0) {
		return true;
	}
	wlr_log(WLR_INFO, "no Lua bindings loaded; using emergency bindings");
	return sweets_config_add_emergency_bindings(config);
}

static bool validate_keyboard_keymap(const struct sweets_config *config) {
	struct xkb_rule_names names = {
		.rules = config->keyboard_rules,
		.model = config->keyboard_model,
		.layout = config->keyboard_layout,
		.variant = config->keyboard_variant,
		.options = config->keyboard_options,
	};
	struct xkb_context *context = xkb_context_new(XKB_CONTEXT_NO_FLAGS);
	if (context == NULL) {
		wlr_log(WLR_ERROR, "failed to create XKB context");
		return false;
	}
	struct xkb_keymap *keymap = xkb_keymap_new_from_names(
		context, &names, XKB_KEYMAP_COMPILE_NO_FLAGS);
	xkb_context_unref(context);
	if (keymap == NULL) {
		wlr_log(WLR_ERROR, "failed to compile configured XKB keymap");
		return false;
	}
	xkb_keymap_unref(keymap);
	return true;
}

static struct sweets_config *load_explicit_config(
	const char *path, struct sweets_config_error *error) {
	if (access(path, R_OK) != 0) {
		wlr_log(WLR_INFO, "no config at %s; using emergency defaults",
			path);
		return sweets_config_default();
	}

	struct sweets_config *config = sweets_config_new_base();
	if (config == NULL) {
		sweets_config_error_set(error, NULL, "out of memory");
		return NULL;
	}
	struct config_loader loader = {
		.config = config,
	};

	if (!load_lua_file(&loader, path, error)) {
		loader_finish(&loader);
		sweets_config_destroy(config);
		return NULL;
	}
	if (!finalize_bindings(&loader) || !ensure_emergency_bindings(config) ||
		!validate_keyboard_keymap(config)) {
		sweets_config_error_set(
			error, path, "invalid key binding or keyboard layout");
		loader_finish(&loader);
		sweets_config_destroy(config);
		return NULL;
	}
	loader_finish(&loader);
	wlr_log(WLR_INFO, "loaded config from %s", path);
	return config;
}

static struct sweets_config *load_layered_config(
	struct sweets_config_error *error) {
	struct sweets_config *config = sweets_config_new_base();
	if (config == NULL) {
		sweets_config_error_set(error, NULL, "out of memory");
		return NULL;
	}
	struct config_loader loader = {
		.config = config,
	};

	const char *system_path = sweets_config_system_path();
	if (access(system_path, R_OK) == 0) {
		if (!load_lua_file(&loader, system_path, error)) {
			loader_finish(&loader);
			sweets_config_destroy(config);
			return NULL;
		}
		wlr_log(WLR_INFO, "loaded system config from %s", system_path);
	} else {
		wlr_log(WLR_ERROR, "no system config at %s", system_path);
	}

	char buf[PATH_MAX];
	if (!sweets_config_user_path(buf, sizeof(buf))) {
		wlr_log(WLR_INFO,
			"no HOME/XDG_CONFIG_HOME; skipping user config");
	} else if (access(buf, R_OK) == 0) {
		if (!load_lua_file(&loader, buf, error)) {
			loader_finish(&loader);
			sweets_config_destroy(config);
			return NULL;
		}
		wlr_log(WLR_INFO, "loaded user config from %s", buf);
	} else {
		wlr_log(WLR_INFO, "no user config at %s", buf);
	}

	if (!finalize_bindings(&loader) || !ensure_emergency_bindings(config) ||
		!validate_keyboard_keymap(config)) {
		sweets_config_error_set(
			error, NULL, "invalid key binding or keyboard layout");
		loader_finish(&loader);
		sweets_config_destroy(config);
		return NULL;
	}
	loader_finish(&loader);
	return config;
}

struct sweets_config *sweets_config_load_report(
	const char *path, struct sweets_config_error *error) {
	if (path != NULL) {
		return load_explicit_config(path, error);
	}
	return load_layered_config(error);
}

struct sweets_config *sweets_config_load(const char *path) {
	return sweets_config_load_report(path, NULL);
}
