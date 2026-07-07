#include "layout/arrange/slots.h"

#include <stdlib.h>
#include <wayland-server-core.h>
#include <wlr/util/log.h> // slot list alloc-failure log

#include "compositor/compositor.h"
#include "config/config.h"
#include "layout/arrange/internal.h"
#include "layout/geometry/tabbed.h"
#include "layout/group/group.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static size_t count_tiled(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	size_t count = 0;
	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (!sweets_arrange_view_skips_tiling(compositor, view)) {
			count++;
		}
	}
	return count;
}

static bool group_emitted(
	const struct sweets_slot_list *list, const struct sweets_group *group) {
	for (size_t i = 0; i < list->len; i++) {
		if (list->items[i].group == group) {
			return true;
		}
	}
	return false;
}

void sweets_slot_list_build(struct sweets_slot_list *list,
	struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	*list = (struct sweets_slot_list){0};

	size_t count = count_tiled(compositor, workspace);
	if (count == 0) {
		return;
	}
	list->items = calloc(count, sizeof(*list->items));
	if (list->items == NULL) {
		wlr_log(WLR_ERROR, "slot list alloc failed (%zu slots)", count);
		return;
	}
	list->cap = count;

	struct sweets_view *view;
	wl_list_for_each (view, &workspace->views, link) {
		if (sweets_arrange_view_skips_tiling(compositor, view)) {
			continue;
		}
		// A group collapses its members into one slot, emitted once at
		// its first tiling-eligible member (checked against slots
		// already placed, so a floating/minimized member never hides
		// the group)
		struct sweets_group *group = view->group;
		if (group != NULL && group_emitted(list, group)) {
			continue;
		}
		if (list->len >= list->cap) {
			break;
		}
		struct sweets_slot *slot = &list->items[list->len++];
		slot->group = group;
		slot->lead = group != NULL ? sweets_group_active(group) : view;
		if (slot->lead == NULL) {
			slot->lead = view;
		}
	}
}

void sweets_slot_list_finish(struct sweets_slot_list *list) {
	free(list->items);
	*list = (struct sweets_slot_list){0};
}

// A group reserves a tab strip at the top of its slot; every member is staged
// into the shared content box below and occlusion reveals only the active tab
static void apply_group(struct sweets_arrange_ctx *ctx,
	struct sweets_group *group, struct wlr_box geo) {
	group->slot = geo;
	const struct sweets_config *config = ctx->compositor->config;
	struct wlr_box content = sweets_tabbed_content_slot(
		geo, 0, config->tabbar_content_gap, config->tabbar_height);
	struct sweets_view *view;
	wl_list_for_each (view, &ctx->workspace->views, link) {
		if (view->group == group && !sweets_arrange_view_skips_tiling(
						    ctx->compositor, view)) {
			sweets_arrange_apply_geometry(
				ctx->compositor, view, content);
		}
	}
}

void sweets_arrange_apply_slot(struct sweets_arrange_ctx *ctx,
	struct sweets_slot *slot, struct wlr_box geo) {
	if (slot->group != NULL) {
		apply_group(ctx, slot->group, geo);
		return;
	}
	sweets_arrange_apply_geometry(ctx->compositor, slot->lead, geo);
}
