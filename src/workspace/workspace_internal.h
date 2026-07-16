#ifndef SWEETS_WORKSPACE_INTERNAL_H
#define SWEETS_WORKSPACE_INTERNAL_H

#include <stdbool.h>

// Helpers shared between workspace.c (state/lifecycle) and navigation.c
// (switch/move policy). Not part of the public workspace API

struct sweets_compositor;
struct sweets_output;
struct sweets_workspace;

// First workspace index pinned to `output` by config, or -1
int sweets_ws_first_owned(struct sweets_output *output);

// First workspace index no config rule pins anywhere, or -1
int sweets_ws_first_unowned(struct sweets_compositor *compositor);

// Output that workspace `index` is pinned to via config, or NULL
struct sweets_output *sweets_ws_owner_output(
	struct sweets_compositor *compositor, int index);

// Output currently displaying workspace `index` (active_workspace), or NULL
struct sweets_output *sweets_ws_output_showing(
	struct sweets_compositor *compositor, int index);

// Output whose workspace `index` holds windows, or NULL if empty everywhere
struct sweets_output *sweets_ws_output_holding(
	struct sweets_compositor *compositor, int index);

// Toggle scene visibility of every view on `output`'s workspace `index`
void sweets_ws_set_visible(
	struct sweets_output *output, int index, bool visible);

// Switch `output` to workspace `index`, hiding the previous one
void sweets_ws_show(struct sweets_compositor *compositor,
	struct sweets_output *output, int index);

// Focus a workspace's most-recently-used view, or clear keyboard focus
void sweets_ws_focus(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace);

// Move every view on `src`'s workspace `index` onto `dst`'s workspace `index`
void sweets_ws_migrate_views(struct sweets_compositor *compositor,
	struct sweets_output *src, struct sweets_output *dst, int index);

#endif
