#include <stdio.h>
#include <stdlib.h>
#include <wlr/types/wlr_output.h>

#include "compositor/compositor.h"
#include "ipc/event.h"
#include "ipc/events/internal.h"
#include "layout/registry.h"
#include "output/output.h"
#include "shell/view/view.h"
#include "util/json.h"
#include "workspace/workspace.h"

static void send_event(struct sweets_compositor *compositor,
	enum sweets_ipc_event event, const char *payload) {
	char *line = NULL;
	size_t size = 0;
	FILE *out = open_memstream(&line, &size);
	if (out == NULL) {
		return;
	}
	fprintf(out, "event %s %s\n", sweets_ipc_event_label(event), payload);
	fclose(out);
	sweets_ipc_broadcast(compositor, event, line, size);
	free(line);
}

static void write_view_ident(FILE *out, struct sweets_view *view) {
	if (view->workspace != NULL && view->workspace->output != NULL) {
		fprintf(out, "output=%s ws=%d ",
			view->workspace->output->wlr_output->name,
			view->workspace->index + 1);
	}
	fprintf(out, "app_id=");
	sweets_json_write_string(out, sweets_view_app_id(view));
	fprintf(out, " title=");
	sweets_json_write_string(out, sweets_view_title(view));
}

static void emit_view_event(struct sweets_compositor *compositor,
	enum sweets_ipc_event event, struct sweets_view *view) {
	char payload[1024] = {0};
	// leave the last byte for the null terminator fmemopen may skip when
	// full
	FILE *out = fmemopen(payload, sizeof(payload) - 1, "w");
	if (out == NULL) {
		return;
	}
	if (view != NULL) {
		write_view_ident(out, view);
	} else {
		fprintf(out, "none");
	}
	fclose(out);
	send_event(compositor, event, payload);
}

void sweets_ipc_emit_focus(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	if (!sweets_ipc_event_wanted(compositor, SWEETS_IPC_EVENT_FOCUS)) {
		return;
	}
	emit_view_event(compositor, SWEETS_IPC_EVENT_FOCUS, view);
}

void sweets_ipc_emit_title(
	struct sweets_compositor *compositor, struct sweets_view *view) {
	if (view == NULL ||
		!sweets_ipc_event_wanted(compositor, SWEETS_IPC_EVENT_TITLE)) {
		return;
	}
	emit_view_event(compositor, SWEETS_IPC_EVENT_TITLE, view);
}

void sweets_ipc_emit_workspace(
	struct sweets_compositor *compositor, struct sweets_output *output) {
	if (output == NULL || !sweets_ipc_event_wanted(
				      compositor, SWEETS_IPC_EVENT_WORKSPACE)) {
		return;
	}
	char payload[128];
	snprintf(payload, sizeof(payload), "output=%s index=%d",
		output->wlr_output->name, output->active_workspace + 1);
	send_event(compositor, SWEETS_IPC_EVENT_WORKSPACE, payload);
}

void sweets_ipc_emit_layout(struct sweets_compositor *compositor,
	struct sweets_workspace *workspace) {
	if (workspace == NULL ||
		!sweets_ipc_event_wanted(compositor, SWEETS_IPC_EVENT_LAYOUT)) {
		return;
	}
	char payload[192] = {0};
	FILE *out = fmemopen(payload, sizeof(payload) - 1, "w");
	if (out == NULL) {
		return;
	}
	if (workspace->output != NULL) {
		fprintf(out, "output=%s index=%d ",
			workspace->output->wlr_output->name,
			workspace->index + 1);
	}
	fprintf(out, "layout=%s", sweets_layout_kind_name(workspace->layout));
	if (workspace->layout == SWEETS_LAYOUT_MONOCLE) {
		fprintf(out, " tabs=%s", workspace->tabbed ? "on" : "off");
	}
	fclose(out);
	send_event(compositor, SWEETS_IPC_EVENT_LAYOUT, payload);
}
