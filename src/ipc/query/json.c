#include "ipc/query/json.h"

#include <stdbool.h>
#include <stdio.h>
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
#include "util/util.h"
#include "workspace/special.h"
#include "workspace/workspace.h"

// Format an RGBA color as a #RRGGBB or #RRGGBBAA hex string
static void color_hex(char buf[10], const float color[4]) {
	int r = (int)(color[0] * 255.0f + 0.5f);
	int g = (int)(color[1] * 255.0f + 0.5f);
	int b = (int)(color[2] * 255.0f + 0.5f);
	int a = (int)(color[3] * 255.0f + 0.5f);
	if (a == 255) {
		snprintf(buf, 10, "#%02X%02X%02X", r, g, b);
	} else {
		snprintf(buf, 10, "#%02X%02X%02X%02X", r, g, b, a);
	}
}

static void json_color(FILE *out, const char *key, const float color[4]) {
	char buf[10];
	color_hex(buf, color);
	fprintf(out, "\"%s\":", key);
	sweets_json_write_string(out, buf);
}

void sweets_ipc_json_outputs(struct sweets_compositor *compositor, FILE *out) {
	fprintf(out, "OK\n[");
	bool first = true;
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		struct wlr_box box;
		wlr_output_layout_get_box(
			compositor->output_layout, output->wlr_output, &box);
		fprintf(out, "%s{", first ? "" : ",");
		first = false;
		fprintf(out, "\"name\":");
		sweets_json_write_string(out, output->wlr_output->name);
		fprintf(out,
			",\"width\":%d,\"height\":%d,\"refresh\":%.3f,\"x\":%d,"
			"\"y\":%d,\"scale\":%.2f,\"workspace\":%d}",
			output->wlr_output->width, output->wlr_output->height,
			output->wlr_output->refresh / 1000.0, box.x, box.y,
			output->wlr_output->scale,
			output->active_workspace + 1);
	}
	fprintf(out, "]\n");
}

void sweets_ipc_json_output(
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
		bool vrr = output->wlr_output->adaptive_sync_status ==
			   WLR_OUTPUT_ADAPTIVE_SYNC_ENABLED;
		fprintf(out, "OK\n{");
		fprintf(out, "\"name\":");
		sweets_json_write_string(out, output->wlr_output->name);
		fprintf(out, ",\"enabled\":%s",
			sweets_json_bool(output->wlr_output->enabled));
		fprintf(out,
			",\"x\":%d,\"y\":%d,\"width\":%d,\"height\":%d,"
			"\"refresh\":%.3f,\"scale\":%.2f",
			box.x, box.y, output->wlr_output->width,
			output->wlr_output->height,
			output->wlr_output->refresh / 1000.0,
			output->wlr_output->scale);
		fprintf(out, ",\"transform\":");
		sweets_json_write_string(out,
			sweets_transform_name(output->wlr_output->transform));
		fprintf(out, ",\"adaptive_sync\":%s", sweets_json_bool(vrr));
		fprintf(out,
			",\"usable\":{\"x\":%d,\"y\":%d,\"width\":%d,"
			"\"height\":%d}",
			usable.x, usable.y, usable.width, usable.height);
		fprintf(out, ",\"active_workspace\":%d,\"master\":%.1f}\n",
			output->active_workspace + 1, output->master_percent);
		return;
	}
	fprintf(out, "ERR no output named '%s'\n", name);
}

static void json_workspace_entry(FILE *out, const char *output_name, int index,
	int windows, const struct sweets_workspace *ws, bool active) {
	fprintf(out, "{\"output\":");
	sweets_json_write_string(out, output_name);
	fprintf(out, ",\"index\":%d,\"windows\":%d,\"layout\":", index,
		windows);
	sweets_json_write_string(out, sweets_layout_kind_name(ws->layout));
	fprintf(out, ",\"master_position\":");
	sweets_json_write_string(
		out, sweets_master_position_name(ws->master_position));
	fprintf(out, ",\"active\":%s}", sweets_json_bool(active));
}

void sweets_ipc_json_workspaces(
	struct sweets_compositor *compositor, FILE *out) {
	fprintf(out, "OK\n{\"workspaces\":[");
	bool first = true;
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
			int count =
				wl_list_length(&output->workspaces[i].views);
			if (i >= compositor->config->workspace_limit &&
				count == 0) {
				continue;
			}
			if (count == 0 && i != output->active_workspace) {
				continue;
			}
			fprintf(out, "%s", first ? "" : ",");
			first = false;
			json_workspace_entry(out, output->wlr_output->name,
				i + 1, count, &output->workspaces[i],
				i == output->active_workspace);
		}
	}
	fprintf(out, "],\"special\":");
	struct sweets_workspace *special = sweets_special_workspace(compositor);
	if (special == NULL) {
		fprintf(out, "null}\n");
		return;
	}
	fprintf(out,
		"{\"windows\":%d,\"layout\":", wl_list_length(&special->views));
	sweets_json_write_string(out, sweets_layout_kind_name(special->layout));
	fprintf(out, ",\"master_position\":");
	sweets_json_write_string(
		out, sweets_master_position_name(special->master_position));
	fprintf(out, ",\"visible\":%s}}\n",
		sweets_json_bool(sweets_special_workspace_visible(compositor)));
}

void sweets_ipc_json_views(struct sweets_compositor *compositor, FILE *out) {
	struct wlr_surface *focused =
		compositor->seat->wlr_seat->keyboard_state.focused_surface;
	fprintf(out, "OK\n[");
	bool first = true;
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
			struct sweets_view *view;
			wl_list_for_each (
				view, &output->workspaces[i].views, link) {
				const char *app_id = sweets_view_app_id(view);
				fprintf(out,
					"%s{\"output\":", first ? "" : ",");
				first = false;
				sweets_json_write_string(
					out, output->wlr_output->name);
				fprintf(out,
					",\"workspace\":%d,\"app_id\":", i + 1);
				if (app_id != NULL) {
					sweets_json_write_string(out, app_id);
				} else {
					fprintf(out, "null");
				}
				fprintf(out, ",\"title\":");
				sweets_json_write_string(
					out, sweets_view_title(view));
				fprintf(out,
					",\"floating\":%s,\"minimized\":%s,"
					"\"fullscreen\":%s,\"maximized\":%s,"
					"\"focused\":%s,\"icon\":",
					sweets_json_bool(view->floating),
					sweets_json_bool(view->minimized),
					sweets_json_bool(
						view->mode ==
						SWEETS_VIEW_FULLSCREEN),
					sweets_json_bool(view->mode ==
							 SWEETS_VIEW_MAXIMIZED),
					sweets_json_bool(
						view->surface == focused));
				if (view->icon_name != NULL) {
					sweets_json_write_string(
						out, view->icon_name);
				} else {
					fprintf(out, "null");
				}
				fprintf(out, "}");
			}
		}
	}
	fprintf(out, "]\n");
}

void sweets_ipc_json_config(struct sweets_compositor *compositor, FILE *out) {
	const struct sweets_config *c = compositor->config;
	fprintf(out, "OK\n{\"mod_key\":");
	sweets_json_write_string(out, sweets_modifier_name(c->mod_key));
	fprintf(out, ",");
	json_color(out, "background", c->background);
	fprintf(out, ",");
	json_color(out, "special_dim", c->special_dim);
	fprintf(out,
		",\"gap_inner\":%d,\"gap_outer\":%d,\"smart_gaps\":%s,"
		"\"master\":%d,\"new_window\":",
		c->gap_inner, c->gap_outer, sweets_json_bool(c->smart_gaps),
		c->master_percent);
	sweets_json_write_string(out,
		c->new_window == SWEETS_NEW_WINDOW_MASTER ? "master" : "stack");
	fprintf(out,
		",\"border_width\":%d,\"border_radius\":%d,"
		"\"smart_borders\":%s,",
		c->border_width, c->border_radius,
		sweets_json_bool(c->smart_borders));
	json_color(out, "border_focused", c->border_focused);
	fprintf(out, ",");
	json_color(out, "border_unfocused", c->border_unfocused);
	fprintf(out,
		",\"pointer_follow_focus\":%s,"
		"\"pointer_follow_focus_restore\":%s,"
		"\"pointer_follow_workspace\":%s,"
		"\"pointer_follow_new_window\":%s,"
		"\"pointer_hide_when_following\":%s,",
		sweets_json_bool(c->pointer_follow_focus),
		sweets_json_bool(c->pointer_follow_focus_restore),
		sweets_json_bool(c->pointer_follow_workspace),
		sweets_json_bool(c->pointer_follow_new_window),
		sweets_json_bool(c->pointer_hide_when_following));
	json_color(out, "notify_background", c->notify_background);
	fprintf(out, ",");
	json_color(out, "notify_text", c->notify_text);
	fprintf(out, ",");
	json_color(out, "notify_accent", c->notify_accent);
	fprintf(out, ",\"notify_font\":");
	if (c->notify_font != NULL) {
		sweets_json_write_string(out, c->notify_font);
	} else {
		fprintf(out, "null");
	}
	fprintf(out, "}\n");
}

void sweets_ipc_json_config_sources(
	struct sweets_compositor *compositor, FILE *out) {
	const struct sweets_config *c = compositor->config;
	fprintf(out, "OK\n{\"count\":%zu,\"sources\":[", c->source_count);
	for (size_t i = 0; i < c->source_count; i++) {
		fprintf(out, "%s", i == 0 ? "" : ",");
		sweets_json_write_string(out, c->sources[i]);
	}
	fprintf(out, "]}\n");
}

void sweets_ipc_json_config_error(
	struct sweets_compositor *compositor, FILE *out) {
	const struct sweets_config_error *e = &compositor->config_error;
	fprintf(out, "OK\n{\"error\":%s", sweets_json_bool(e->set));
	if (!e->set) {
		fprintf(out, "}\n");
		return;
	}
	fprintf(out, ",\"file\":");
	if (e->path != NULL) {
		sweets_json_write_string(out, e->path);
	} else {
		fprintf(out, "null");
	}
	fprintf(out, ",\"line\":");
	if (e->line > 0) {
		fprintf(out, "%d", e->line);
	} else {
		fprintf(out, "null");
	}
	fprintf(out, ",\"message\":");
	sweets_json_write_string(out, e->message != NULL ? e->message : "");
	fprintf(out, "}\n");
}
