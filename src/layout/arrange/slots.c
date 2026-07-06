#include "layout/arrange/slots.h"

#include <stdlib.h>
#include <wayland-server-core.h>
#include <wlr/util/log.h>

#include "layout/arrange/internal.h"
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
		if (list->len >= list->cap) {
			break;
		}
		list->items[list->len++].lead = view;
	}
}

void sweets_slot_list_finish(struct sweets_slot_list *list) {
	free(list->items);
	*list = (struct sweets_slot_list){0};
}

void sweets_arrange_apply_slot(struct sweets_arrange_ctx *ctx,
	struct sweets_slot *slot, struct wlr_box geo) {
	sweets_arrange_apply_geometry(ctx->compositor, slot->lead, geo);
}
