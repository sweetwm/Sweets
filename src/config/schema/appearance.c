#include <lauxlib.h>
#include <lua.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>

#include "config/config.h"
#include "config/schema/common.h"
#include "config/schema/lua_sections.h"

#define SWEETS_MAX_BORDER 64
#define SWEETS_MAX_BORDER_RADIUS 4096
#define SWEETS_MIN_TABBAR_HEIGHT 8
#define SWEETS_MAX_TABBAR_HEIGHT 256
#define SWEETS_MAX_TABBAR_GAP 512

int sweets_lua_border(lua_State *lua) {
	struct sweets_config *config = sweets_schema_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"width", "radius", "smart", "focused",
		"unfocused", "urgent", NULL};
	sweets_schema_validate_fields(lua, 1, "border", allowed);

	int width;
	if (sweets_schema_optional_integer(lua, 1, "width", &width)) {
		if (width < 0 || width > SWEETS_MAX_BORDER) {
			return luaL_error(lua,
				"border width must be between 0 and %d",
				SWEETS_MAX_BORDER);
		}
		config->border_width = width;
	}
	int radius;
	if (sweets_schema_optional_integer(lua, 1, "radius", &radius)) {
		if (radius < 0 || radius > SWEETS_MAX_BORDER_RADIUS) {
			return luaL_error(lua,
				"border radius must be between 0 and %d",
				SWEETS_MAX_BORDER_RADIUS);
		}
		config->border_radius = radius;
	}
	bool smart;
	if (sweets_schema_optional_boolean(lua, 1, "smart", &smart)) {
		config->smart_borders = smart;
	}
	const char *focused = sweets_schema_optional_string(lua, 1, "focused");
	if (focused != NULL &&
		!sweets_schema_parse_color(focused, config->border_focused)) {
		return luaL_error(lua, "invalid focused border color");
	}
	const char *unfocused =
		sweets_schema_optional_string(lua, 1, "unfocused");
	if (unfocused != NULL && !sweets_schema_parse_color(
					 unfocused, config->border_unfocused)) {
		return luaL_error(lua, "invalid unfocused border color");
	}
	const char *urgent = sweets_schema_optional_string(lua, 1, "urgent");
	if (urgent != NULL &&
		!sweets_schema_parse_color(urgent, config->border_urgent)) {
		return luaL_error(lua, "invalid urgent border color");
	}
	return 0;
}

int sweets_lua_tabbar(lua_State *lua) {
	struct sweets_config *config = sweets_schema_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {"height", "gap", "content_gap", "font",
		"active_bg", "active_fg", "inactive_bg", "inactive_fg",
		"urgent_bg", "urgent_fg", NULL};
	sweets_schema_validate_fields(lua, 1, "tabbar", allowed);

	int height;
	if (sweets_schema_optional_integer(lua, 1, "height", &height)) {
		if (height < SWEETS_MIN_TABBAR_HEIGHT ||
			height > SWEETS_MAX_TABBAR_HEIGHT) {
			return luaL_error(lua,
				"tabbar height must be between %d and %d",
				SWEETS_MIN_TABBAR_HEIGHT,
				SWEETS_MAX_TABBAR_HEIGHT);
		}
		config->tabbar_height = height;
	}
	int gap;
	if (sweets_schema_optional_integer(lua, 1, "gap", &gap)) {
		if (gap < 0 || gap > SWEETS_MAX_TABBAR_GAP) {
			return luaL_error(lua,
				"tabbar gap must be between 0 and %d",
				SWEETS_MAX_TABBAR_GAP);
		}
		config->tabbar_gap = gap;
	}
	int content_gap;
	if (sweets_schema_optional_integer(
		    lua, 1, "content_gap", &content_gap)) {
		if (content_gap < 0 || content_gap > SWEETS_MAX_GAP) {
			return luaL_error(lua,
				"tabbar content_gap must be between 0 and %d",
				SWEETS_MAX_GAP);
		}
		config->tabbar_content_gap = content_gap;
	}
	const char *active_bg =
		sweets_schema_optional_string(lua, 1, "active_bg");
	if (active_bg != NULL && !sweets_schema_parse_color(
					 active_bg, config->tabbar_active_bg)) {
		return luaL_error(lua, "invalid tabbar active_bg color");
	}
	const char *active_fg =
		sweets_schema_optional_string(lua, 1, "active_fg");
	if (active_fg != NULL && !sweets_schema_parse_color(
					 active_fg, config->tabbar_active_fg)) {
		return luaL_error(lua, "invalid tabbar active_fg color");
	}
	const char *inactive_bg =
		sweets_schema_optional_string(lua, 1, "inactive_bg");
	if (inactive_bg != NULL && !sweets_schema_parse_color(inactive_bg,
					   config->tabbar_inactive_bg)) {
		return luaL_error(lua, "invalid tabbar inactive_bg color");
	}
	const char *inactive_fg =
		sweets_schema_optional_string(lua, 1, "inactive_fg");
	if (inactive_fg != NULL && !sweets_schema_parse_color(inactive_fg,
					   config->tabbar_inactive_fg)) {
		return luaL_error(lua, "invalid tabbar inactive_fg color");
	}
	const char *urgent_bg =
		sweets_schema_optional_string(lua, 1, "urgent_bg");
	if (urgent_bg != NULL && !sweets_schema_parse_color(
					 urgent_bg, config->tabbar_urgent_bg)) {
		return luaL_error(lua, "invalid tabbar urgent_bg color");
	}
	const char *urgent_fg =
		sweets_schema_optional_string(lua, 1, "urgent_fg");
	if (urgent_fg != NULL && !sweets_schema_parse_color(
					 urgent_fg, config->tabbar_urgent_fg)) {
		return luaL_error(lua, "invalid tabbar urgent_fg color");
	}
	const char *font = sweets_schema_optional_string(lua, 1, "font");
	if (font != NULL) {
		char *owned = strdup(font);
		if (owned == NULL) {
			return luaL_error(
				lua, "out of memory setting tabbar font");
		}
		free(config->tabbar_font);
		config->tabbar_font = owned;
	}
	return 0;
}

int sweets_lua_notify(lua_State *lua) {
	struct sweets_config *config = sweets_schema_config(lua);
	luaL_checktype(lua, 1, LUA_TTABLE);
	const char *const allowed[] = {
		"background", "text", "accent", "font", NULL};
	sweets_schema_validate_fields(lua, 1, "notify", allowed);

	const char *background =
		sweets_schema_optional_string(lua, 1, "background");
	if (background != NULL && !sweets_schema_parse_color(background,
					  config->notify_background)) {
		return luaL_error(lua, "invalid notify background color");
	}
	const char *text = sweets_schema_optional_string(lua, 1, "text");
	if (text != NULL &&
		!sweets_schema_parse_color(text, config->notify_text)) {
		return luaL_error(lua, "invalid notify text color");
	}
	const char *accent = sweets_schema_optional_string(lua, 1, "accent");
	if (accent != NULL &&
		!sweets_schema_parse_color(accent, config->notify_accent)) {
		return luaL_error(lua, "invalid notify accent color");
	}
	const char *font = sweets_schema_optional_string(lua, 1, "font");
	if (font != NULL) {
		char *owned = strdup(font);
		if (owned == NULL) {
			return luaL_error(
				lua, "out of memory setting notify font");
		}
		free(config->notify_font);
		config->notify_font = owned;
	}
	return 0;
}
