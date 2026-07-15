#ifndef SWEETS_LAYOUT_TRANSITION_H
#define SWEETS_LAYOUT_TRANSITION_H

#include <stdbool.h>

#include "layout/registry.h"

struct sweets_workspace;

enum sweets_layout_transition_decision {
	SWEETS_LAYOUT_TRANSITION_IGNORE,
	SWEETS_LAYOUT_TRANSITION_APPLY,
	SWEETS_LAYOUT_TRANSITION_DEFER,
};

struct sweets_layout_transition {
	bool active;
	bool pending;
	enum sweets_layout_kind from;
	enum sweets_layout_kind to;
	enum sweets_layout_kind pending_kind;
};

void sweets_layout_transition_init(struct sweets_workspace *workspace);

enum sweets_layout_transition_decision sweets_layout_transition_request(
	struct sweets_workspace *workspace, enum sweets_layout_kind kind,
	bool coordinate);

enum sweets_layout_kind sweets_layout_transition_requested(
	const struct sweets_workspace *workspace);

bool sweets_layout_transition_take_settled(
	struct sweets_workspace *workspace, enum sweets_layout_kind *next);

void sweets_layout_transition_cancel(struct sweets_workspace *workspace);

#endif
