#include "workspace/ext_workspace.h"

#include <stdio.h>
#include <wayland-protocols/ext-workspace-v1-enum.h>
#include <wlr/types/wlr_ext_workspace_v1.h>
#include <wlr/types/wlr_output.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "diagnostics/trace.h"
#include "output/output.h"
#include "session/lock.h"
#include "workspace/workspace.h"

#define SWEETS_EXT_WORKSPACE_VERSION 1

static const uint32_t workspace_caps =
	EXT_WORKSPACE_HANDLE_V1_WORKSPACE_CAPABILITIES_ACTIVATE;

static const uint32_t group_caps = 0;

static void handle_commit(struct wl_listener *listener, void *data) {
	struct sweets_compositor *compositor =
		wl_container_of(listener, compositor, ext_workspace_commit);
	struct wlr_ext_workspace_v1_commit_event *event = data;
	struct wlr_ext_workspace_v1_request *request;

	if (sweets_session_lock_active(compositor)) {
		return;
	}

	wl_list_for_each (request, event->requests, link) {
		if (request->type != WLR_EXT_WORKSPACE_V1_REQUEST_ACTIVATE ||
			request->activate.workspace == NULL) {
			continue;
		}
		struct sweets_workspace *workspace =
			request->activate.workspace->data;
		if (workspace != NULL) {
			sweets_trace_focus(
				"ext_workspace activate output=%s index=%d",
				workspace->output->wlr_output->name,
				workspace->index);
			sweets_workspace_switch(compositor, workspace->output,
				workspace->index);
		}
	}
}

static const char *workspace_name(int index) {
	static const char *names[SWEETS_WORKSPACE_COUNT] = {
		"1",
		"2",
		"3",
		"4",
		"5",
		"6",
		"7",
		"8",
		"9",
		"10",
	};
	return names[index];
}

bool sweets_ext_workspace_init(struct sweets_compositor *compositor) {
	compositor->ext_workspace_manager = wlr_ext_workspace_manager_v1_create(
		compositor->wl_display, SWEETS_EXT_WORKSPACE_VERSION);
	if (compositor->ext_workspace_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create ext workspace manager");
		return false;
	}

	compositor->ext_workspace_commit.notify = handle_commit;
	wl_signal_add(&compositor->ext_workspace_manager->events.commit,
		&compositor->ext_workspace_commit);
	return true;
}

void sweets_ext_workspace_finish(struct sweets_compositor *compositor) {
	if (compositor->ext_workspace_manager != NULL) {
		wl_list_remove(&compositor->ext_workspace_commit.link);
		compositor->ext_workspace_manager = NULL;
	}
}

static bool create_workspace_handle(struct sweets_workspace *workspace) {
	struct sweets_output *output = workspace->output;
	char id[128];
	int written = snprintf(id, sizeof(id), "%s:%d",
		output->wlr_output->name, workspace->index + 1);
	if (written < 0 || (size_t)written >= sizeof(id)) {
		wlr_log(WLR_ERROR, "failed to build workspace id for %s",
			output->wlr_output->name);
		return false;
	}

	workspace->ext_workspace = wlr_ext_workspace_handle_v1_create(
		output->compositor->ext_workspace_manager, id, workspace_caps);
	if (workspace->ext_workspace == NULL) {
		wlr_log(WLR_ERROR, "failed to create ext workspace %s",
			workspace_name(workspace->index));
		return false;
	}

	workspace->ext_workspace->data = workspace;
	wlr_ext_workspace_handle_v1_set_group(
		workspace->ext_workspace, output->ext_workspace_group);
	wlr_ext_workspace_handle_v1_set_name(
		workspace->ext_workspace, workspace_name(workspace->index));
	uint32_t coordinate = (uint32_t)workspace->index;
	wlr_ext_workspace_handle_v1_set_coordinates(
		workspace->ext_workspace, &coordinate, 1);
	sweets_ext_workspace_update(workspace);
	return true;
}

bool sweets_ext_workspace_output_create(struct sweets_output *output) {
	if (output->compositor->ext_workspace_manager == NULL) {
		return true;
	}

	output->ext_workspace_group = wlr_ext_workspace_group_handle_v1_create(
		output->compositor->ext_workspace_manager, group_caps);
	if (output->ext_workspace_group == NULL) {
		wlr_log(WLR_ERROR, "failed to create ext workspace group");
		return false;
	}
	wlr_ext_workspace_group_handle_v1_output_enter(
		output->ext_workspace_group, output->wlr_output);

	for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
		if (!create_workspace_handle(&output->workspaces[i])) {
			sweets_ext_workspace_output_destroy(output);
			return false;
		}
	}
	return true;
}

void sweets_ext_workspace_output_destroy(struct sweets_output *output) {
	for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
		struct sweets_workspace *workspace = &output->workspaces[i];
		if (workspace->ext_workspace != NULL) {
			wlr_ext_workspace_handle_v1_destroy(
				workspace->ext_workspace);
			workspace->ext_workspace = NULL;
		}
	}

	if (output->ext_workspace_group != NULL) {
		wlr_ext_workspace_group_handle_v1_output_leave(
			output->ext_workspace_group, output->wlr_output);
		wlr_ext_workspace_group_handle_v1_destroy(
			output->ext_workspace_group);
		output->ext_workspace_group = NULL;
	}
}

void sweets_ext_workspace_update(struct sweets_workspace *workspace) {
	if (workspace->ext_workspace == NULL) {
		return;
	}

	bool active = workspace->output->active_workspace == workspace->index;
	bool disabled = workspace->index >=
			workspace->output->compositor->config->workspace_limit;
	wlr_ext_workspace_handle_v1_set_active(
		workspace->ext_workspace, active);
	wlr_ext_workspace_handle_v1_set_hidden(
		workspace->ext_workspace, disabled);
	wlr_ext_workspace_handle_v1_set_urgent(workspace->ext_workspace, false);
}

void sweets_ext_workspace_update_output(struct sweets_output *output) {
	for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
		sweets_ext_workspace_update(&output->workspaces[i]);
	}
}
