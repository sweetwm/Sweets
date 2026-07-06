#include "ipc/query/query.h"

#include <stdbool.h>
#include <string.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_seat.h>

#include "compositor/compositor.h"
#include "config/binding.h"
#include "config/config.h"
#include "input/input.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "workspace/special.h"
#include "workspace/workspace.h"

static const char *bool_str(bool value) {
	return value ? "true" : "false";
}

// Tab-strip suffix, only meaningful on monocle
static const char *tabs_suffix(const struct sweets_workspace *workspace) {
	if (workspace->layout != SWEETS_LAYOUT_MONOCLE) {
		return "";
	}
	return workspace->tabbed ? " tabs=on" : " tabs=off";
}

static void print_color(FILE *out, const char *key, const float color[4]) {
	int r = (int)(color[0] * 255.0f + 0.5f);
	int g = (int)(color[1] * 255.0f + 0.5f);
	int b = (int)(color[2] * 255.0f + 0.5f);
	int a = (int)(color[3] * 255.0f + 0.5f);
	if (a == 255) {
		fprintf(out, "%s #%02X%02X%02X\n", key, r, g, b);
	} else {
		fprintf(out, "%s #%02X%02X%02X%02X\n", key, r, g, b, a);
	}
}

void sweets_ipc_query_outputs(struct sweets_compositor *compositor, FILE *out) {
	fprintf(out, "OK\n");
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		struct wlr_box box;
		wlr_output_layout_get_box(
			compositor->output_layout, output->wlr_output, &box);
		fprintf(out,
			"output %s %dx%d@%.3f pos=%d,%d scale=%.2f ws=%d\n",
			output->wlr_output->name, output->wlr_output->width,
			output->wlr_output->height,
			output->wlr_output->refresh / 1000.0, box.x, box.y,
			output->wlr_output->scale,
			output->active_workspace + 1);
	}
}

void sweets_ipc_query_output(
	struct sweets_compositor *compositor, const char *name, FILE *out) {
	if (name == NULL) {
		fprintf(out, "ERR output requires a name\n");
		return;
	}
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (strcmp(output->wlr_output->name, name) != 0) {
			continue;
		}
		struct wlr_box box;
		wlr_output_layout_get_box(
			compositor->output_layout, output->wlr_output, &box);
		struct wlr_box usable = output->usable_area;
		fprintf(out, "OK\n");
		fprintf(out, "output %s\n", output->wlr_output->name);
		fprintf(out, "enabled %s\n",
			bool_str(output->wlr_output->enabled));
		fprintf(out, "position %d,%d\n", box.x, box.y);
		fprintf(out, "size %dx%d\n", output->wlr_output->width,
			output->wlr_output->height);
		fprintf(out, "refresh %.3f\n",
			output->wlr_output->refresh / 1000.0);
		fprintf(out, "scale %.2f\n", output->wlr_output->scale);
		fprintf(out, "transform %s\n",
			sweets_transform_name(output->wlr_output->transform));
		fprintf(out, "adaptive_sync %s\n",
			bool_str(output->wlr_output->adaptive_sync_status ==
				 WLR_OUTPUT_ADAPTIVE_SYNC_ENABLED));
		fprintf(out, "usable %d,%d %dx%d\n", usable.x, usable.y,
			usable.width, usable.height);
		fprintf(out, "active_workspace %d\n",
			output->active_workspace + 1);
		fprintf(out, "master %.1f\n", output->master_percent);
		return;
	}
	fprintf(out, "ERR no output named '%s'\n", name);
}

void sweets_ipc_query_workspaces(
	struct sweets_compositor *compositor, FILE *out) {
	fprintf(out, "OK\n");
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
			int count =
				wl_list_length(&output->workspaces[i].views);
			// hide disabled workspaces unless windows are stranded
			if (i >= compositor->config->workspace_limit &&
				count == 0) {
				continue;
			}
			if (count == 0 && i != output->active_workspace) {
				continue;
			}
			fprintf(out,
				"workspace %s %d windows=%d layout=%s%s "
				"master=%s%s\n",
				output->wlr_output->name, i + 1, count,
				sweets_layout_kind_name(
					output->workspaces[i].layout),
				tabs_suffix(&output->workspaces[i]),
				sweets_master_position_name(
					output->workspaces[i].master_position),
				i == output->active_workspace ? " active" : "");
		}
	}

	struct sweets_workspace *special = sweets_special_workspace(compositor);
	if (special != NULL) {
		fprintf(out, "special windows=%d layout=%s%s master=%s%s\n",
			wl_list_length(&special->views),
			sweets_layout_kind_name(special->layout),
			tabs_suffix(special),
			sweets_master_position_name(special->master_position),
			sweets_special_workspace_visible(compositor)
				? " visible"
				: "");
	}
}

void sweets_ipc_query_views(struct sweets_compositor *compositor, FILE *out) {
	struct wlr_surface *focused =
		compositor->seat->wlr_seat->keyboard_state.focused_surface;
	fprintf(out, "OK\n");
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
			struct sweets_view *view;
			wl_list_for_each (
				view, &output->workspaces[i].views, link) {
				const char *app_id = sweets_view_app_id(view);
				const char *title = sweets_view_title(view);
				bool is_focused = view->surface == focused;
				// title is quoted and last since it may contain
				// spaces
				fprintf(out,
					"view %s ws=%d %s%s%s%s%s%s%s%s%s "
					"title=\"%s\"\n",
					output->wlr_output->name, i + 1,
					app_id ? app_id : "(no app-id)",
					view->floating ? " floating" : "",
					view->minimized ? " minimized" : "",
					view->mode == SWEETS_VIEW_FULLSCREEN
						? " fullscreen"
						: "",
					view->mode == SWEETS_VIEW_MAXIMIZED
						? " maximized"
						: "",
					is_focused ? " focused" : "",
					view->icon_name ? " icon=\"" : "",
					view->icon_name ? view->icon_name : "",
					view->icon_name ? "\"" : "",
					title ? title : "");
			}
		}
	}
}

// Active general/layout settings, so the running config is introspectable
void sweets_ipc_query_config(struct sweets_compositor *compositor, FILE *out) {
	const struct sweets_config *c = compositor->config;
	fprintf(out, "OK\n");
	fprintf(out, "mod_key %s\n", sweets_modifier_name(c->mod_key));
	print_color(out, "background", c->background);
	print_color(out, "special_dim", c->special_dim);
	fprintf(out, "gap_inner %d\n", c->gap_inner);
	fprintf(out, "gap_outer %d\n", c->gap_outer);
	fprintf(out, "smart_gaps %s\n", bool_str(c->smart_gaps));
	fprintf(out, "master %d\n", c->master_percent);
	fprintf(out, "new_window %s\n",
		c->new_window == SWEETS_NEW_WINDOW_MASTER ? "master" : "stack");
	fprintf(out, "border_width %d\n", c->border_width);
	print_color(out, "border_focused", c->border_focused);
	print_color(out, "border_unfocused", c->border_unfocused);
	fprintf(out, "pointer_follow_focus %s\n",
		bool_str(c->pointer_follow_focus));
	fprintf(out, "pointer_follow_focus_restore %s\n",
		bool_str(c->pointer_follow_focus_restore));
	fprintf(out, "pointer_follow_workspace %s\n",
		bool_str(c->pointer_follow_workspace));
	fprintf(out, "pointer_follow_new_window %s\n",
		bool_str(c->pointer_follow_new_window));
	fprintf(out, "pointer_hide_when_following %s\n",
		bool_str(c->pointer_hide_when_following));
	print_color(out, "notify_background", c->notify_background);
	print_color(out, "notify_text", c->notify_text);
	print_color(out, "notify_accent", c->notify_accent);
	fprintf(out, "notify_font %s\n",
		c->notify_font != NULL ? c->notify_font : "(default)");
}

void sweets_ipc_query_config_sources(
	struct sweets_compositor *compositor, FILE *out) {
	const struct sweets_config *c = compositor->config;
	fprintf(out, "OK\n");
	fprintf(out, "count %zu\n", c->source_count);
	for (size_t i = 0; i < c->source_count; i++) {
		fprintf(out, "source %s\n", c->sources[i]);
	}
}

void sweets_ipc_query_config_error(
	struct sweets_compositor *compositor, FILE *out) {
	const struct sweets_config_error *e = &compositor->config_error;
	fprintf(out, "OK\n");
	fprintf(out, "error %s\n", bool_str(e->set));
	if (!e->set) {
		return;
	}
	if (e->path != NULL) {
		fprintf(out, "file %s\n", e->path);
	}
	if (e->line > 0) {
		fprintf(out, "line %d\n", e->line);
	}
	fprintf(out, "message %s\n", e->message != NULL ? e->message : "");
}
