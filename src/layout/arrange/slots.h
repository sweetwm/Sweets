#ifndef SWEETS_LAYOUT_ARRANGE_SLOTS_H
#define SWEETS_LAYOUT_ARRANGE_SLOTS_H

#include <stddef.h>
#include <wlr/util/box.h>

struct sweets_compositor;
struct sweets_workspace;
struct sweets_view;
struct sweets_group;
struct sweets_arrange_ctx;

struct sweets_slot {
	struct sweets_view *lead; // representative view for geometry + weights
	struct sweets_group *group; // non-NULL: a tabbed group fills this slot
};

struct sweets_slot_list {
	struct sweets_slot *items;
	size_t len;
	size_t cap;
};

void sweets_slot_list_build(struct sweets_slot_list *list,
	struct sweets_compositor *compositor,
	struct sweets_workspace *workspace);

void sweets_slot_list_finish(struct sweets_slot_list *list);

void sweets_arrange_apply_slot(struct sweets_arrange_ctx *ctx,
	struct sweets_slot *slot, struct wlr_box geo);

#endif
