#include <string.h>
#include <wlr/types/wlr_output.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "output/output.h"
#include "shell/rules.h"
#include "shell/view/view.h"

static bool matches(
	const struct sweets_view_rule *rule, struct sweets_view *view) {
	if (rule->backend == SWEETS_RULE_XDG && view->type != SWEETS_VIEW_XDG) {
		return false;
	}
	if (rule->backend == SWEETS_RULE_XWAYLAND &&
		view->type != SWEETS_VIEW_XWAYLAND) {
		return false;
	}
	const char *app_id = sweets_view_app_id(view),
		   *title = sweets_view_title(view);
	return (rule->app_id == NULL ||
		       (app_id != NULL && strcmp(rule->app_id, app_id) == 0)) &&
	       (rule->title == NULL ||
		       (title != NULL && strcmp(rule->title, title) == 0));
}

struct sweets_view_rule_result sweets_view_rules_resolve(
	struct sweets_view *view) {
	struct sweets_view_rule_result result = {.workspace = -1};
	const struct sweets_config *config = view->compositor->config;
	for (size_t i = 0; i < config->view_rule_count; i++) {
		const struct sweets_view_rule *rule = &config->view_rules[i];
		if (!matches(rule, view)) {
			continue;
		}
		if (rule->monitor != NULL) {
			struct sweets_output *output;
			wl_list_for_each (
				output, &view->compositor->outputs, link) {
				if (strcmp(output->wlr_output->name,
					    rule->monitor) == 0) {
					result.output = output;
				}
			}
		}
		if (rule->has_workspace) {
			result.has_workspace = true;
			result.workspace = rule->workspace;
		}
		if (rule->has_floating) {
			result.has_floating = true;
			result.floating = rule->floating;
		}
		if (rule->has_focus) {
			result.has_focus = true;
			result.focus = rule->focus;
		}
		if (rule->has_size) {
			result.has_size = true;
			result.width = rule->width;
			result.height = rule->height;
		}
		if (rule->has_anchor) {
			result.has_anchor = true;
			result.anchor = rule->anchor;
		}
		if (rule->has_coords) {
			result.has_coords = true;
			result.coords_x = rule->coords_x;
			result.coords_y = rule->coords_y;
		}
		if (rule->has_maximized) {
			result.has_maximized = true;
			result.maximized = rule->maximized;
		}
		if (rule->has_fullscreen) {
			result.has_fullscreen = true;
			result.fullscreen = rule->fullscreen;
		}
	}
	return result;
}
