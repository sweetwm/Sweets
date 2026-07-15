#ifndef SWEETS_ANIM_LAYOUT_COVER_POLICY_H
#define SWEETS_ANIM_LAYOUT_COVER_POLICY_H

#include <stdbool.h>
#include <stddef.h>

#include "anim/layout/cover_geometry.h"

struct sweets_compositor;
struct sweets_view;
struct sweets_workspace;

bool sweets_layout_cover_entry_candidate(
	struct sweets_compositor *compositor, struct sweets_view *view);
bool sweets_layout_cover_leaving_candidate(
	struct sweets_compositor *compositor, struct sweets_view *view);

struct sweets_view *sweets_layout_cover_entering_winner(
	struct sweets_compositor *compositor,
	struct sweets_workspace *workspace);
struct sweets_view *sweets_layout_cover_leaving_winner(
	struct sweets_compositor *compositor,
	struct sweets_workspace *workspace);

size_t sweets_layout_cover_target_survivors(
	struct sweets_compositor *compositor,
	struct sweets_workspace *workspace,
	struct sweets_view *survivors[SWEETS_LAYOUT_COVER_SURVIVORS]);

size_t sweets_layout_cover_visible_survivors(
	struct sweets_compositor *compositor,
	struct sweets_workspace *workspace,
	struct sweets_view *survivors[SWEETS_LAYOUT_COVER_SURVIVORS]);

bool sweets_layout_cover_non_master_winner(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace, struct sweets_view *winner);

#endif
