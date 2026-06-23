#ifndef SWEETS_RULES_H
#define SWEETS_RULES_H

#include <stdbool.h>

struct sweets_view;
struct sweets_output;

struct sweets_view_rule_result {
	struct sweets_output *output;
	int workspace;
	bool has_workspace;
	bool has_floating;
	bool floating;
	bool has_focus;
	bool focus;
	bool has_size;
	int width, height;
};

struct sweets_view_rule_result sweets_view_rules_resolve(
	struct sweets_view *view);

#endif
