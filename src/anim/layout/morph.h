#ifndef SWEETS_ANIM_LAYOUT_MORPH_H
#define SWEETS_ANIM_LAYOUT_MORPH_H

#include <stdbool.h>
#include <wlr/util/box.h>

#include "layout/registry.h"

struct sweets_view;
struct sweets_workspace;

// Mark stack rows that must follow a shared-slot winner's moving split
void sweets_layout_morph_prepare(struct sweets_workspace *workspace,
	enum sweets_layout_kind from, enum sweets_layout_kind to);

// Classify reverse rows after tile has staged their destination slots
void sweets_layout_morph_prepare_staged(struct sweets_workspace *workspace);

// Return the transient row box coupled to the visible winner
bool sweets_layout_morph_fill_box(
	struct sweets_view *view, struct wlr_box *box);

void sweets_layout_morph_forget_view(struct sweets_view *view);

#endif
