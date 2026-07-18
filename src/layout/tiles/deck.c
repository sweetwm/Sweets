#include "layout/tiles/tiles.h"

#include <wlr/util/box.h>

#include "compositor/compositor.h"
#include "layout/arrange/internal.h"
#include "layout/arrange/slots.h"
#include "layout/geometry/gaps.h"
#include "layout/layout.h"
#include "layout/registry.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static struct wlr_box deck_box(
	bool horizontal, int p, int c, int p_ext, int c_ext) {
	if (horizontal) {
		return (struct wlr_box){
			.x = p, .y = c, .width = p_ext, .height = c_ext};
	}
	return (struct wlr_box){
		.x = c, .y = p, .width = c_ext, .height = p_ext};
}

// Master/stack split like tile, but the stack collapses into one shared slot
// (dwm-style deck)
void sweets_layout_deck_arrange(struct sweets_arrange_ctx *ctx) {
	struct sweets_compositor *compositor = ctx->compositor;
	struct sweets_workspace *workspace = ctx->workspace;
	struct wlr_box area = ctx->area;
	struct sweets_slot_list *slots = ctx->slots;

	int count = (int)slots->len;
	if (count == 0) {
		return;
	}

	struct sweets_resolved_gaps gaps =
		sweets_gaps_resolve(compositor->config, (size_t)count);

	bool horizontal;
	bool master_low;
	sweets_master_position_axes(
		workspace->master_position, &horizontal, &master_low);

	int primary_span = horizontal ? area.width : area.height;
	int cross_span = horizontal ? area.height : area.width;
	int primary_origin = horizontal ? area.x : area.y;
	int cross_origin = horizontal ? area.y : area.x;

	int master_ext =
		sweets_layout_master_extent(compositor->config, primary_span,
			count, sweets_workspace_master_percent(workspace));
	int stack_ext = primary_span - 2 * gaps.outer - gaps.inner - master_ext;
	int cross_ext = cross_span - 2 * gaps.outer;
	int cross_c = cross_origin + gaps.outer;

	int master_p;
	int stack_p;
	if (master_low) {
		master_p = primary_origin + gaps.outer;
		stack_p = primary_origin + gaps.outer + master_ext + gaps.inner;
	} else {
		stack_p = primary_origin + gaps.outer;
		master_p = primary_origin + gaps.outer + stack_ext + gaps.inner;
	}

	struct wlr_box master_box =
		deck_box(horizontal, master_p, cross_c, master_ext, cross_ext);
	struct wlr_box stack_box =
		deck_box(horizontal, stack_p, cross_c, stack_ext, cross_ext);

	for (size_t i = 0; i < slots->len; i++) {
		sweets_arrange_apply_slot(
			ctx, &slots->items[i], i == 0 ? master_box : stack_box);
	}
}
