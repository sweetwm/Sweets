#ifndef SWEETS_LUA_SECTIONS_H
#define SWEETS_LUA_SECTIONS_H

#include <lua.h>

int sweets_lua_general(lua_State *lua);
int sweets_lua_animations(lua_State *lua);
int sweets_lua_special(lua_State *lua);
int sweets_lua_layout(lua_State *lua);
int sweets_lua_gaps(lua_State *lua);
int sweets_lua_border(lua_State *lua);
int sweets_lua_tabbar(lua_State *lua);
int sweets_lua_notify(lua_State *lua);
int sweets_lua_keyboard(lua_State *lua);
int sweets_lua_cursor(lua_State *lua);
int sweets_lua_pointer(lua_State *lua);
int sweets_lua_input(lua_State *lua);
int sweets_lua_monitor(lua_State *lua);
int sweets_lua_workspace(lua_State *lua);
int sweets_lua_env(lua_State *lua);
int sweets_lua_exec_once(lua_State *lua);
int sweets_lua_rule(lua_State *lua);

#endif
