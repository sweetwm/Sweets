#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_xdg_shell.h>

#include "compositor.h"
#include "config/config.h"
#include "input/input.h"
#include "ipc/ipc.h"
#include "layout/layout.h"
#include "output.h"
#include "shell/view.h"
#include "workspace/workspace.h"

static void print_outputs(struct sweets_compositor *compositor, FILE *out) {
	fprintf(out, "OK\n");
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		fprintf(out, "output %s %dx%d ws=%d\n",
			output->wlr_output->name, output->wlr_output->width,
			output->wlr_output->height,
			output->active_workspace + 1);
	}
}

static void print_workspaces(struct sweets_compositor *compositor, FILE *out) {
	fprintf(out, "OK\n");
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
			int count =
				wl_list_length(&output->workspaces[i].views);
			if (count == 0 && i != output->active_workspace) {
				continue;
			}
			fprintf(out, "workspace %s %d windows=%d%s\n",
				output->wlr_output->name, i + 1, count,
				i == output->active_workspace ? " active" : "");
		}
	}
}

static void print_views(struct sweets_compositor *compositor, FILE *out) {
	struct wlr_surface *focused =
		compositor->seat->wlr_seat->keyboard_state.focused_surface;
	fprintf(out, "OK\n");
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		for (int i = 0; i < SWEETS_WORKSPACE_COUNT; i++) {
			struct sweets_view *view;
			wl_list_for_each (
				view, &output->workspaces[i].views, link) {
				const char *app_id = view->xdg_toplevel->app_id;
				bool is_focused =
					view->xdg_toplevel->base->surface ==
					focused;
				fprintf(out, "view %s ws=%d %s%s%s\n",
					output->wlr_output->name, i + 1,
					app_id ? app_id : "(no app-id)",
					view->floating ? " floating" : "",
					is_focused ? " focused" : "");
			}
		}
	}
}

// "workspace <1-9>": switch the current output to that workspace
static void cmd_workspace(
	struct sweets_compositor *compositor, const char *arg, FILE *out) {
	if (arg == NULL) {
		fprintf(out, "ERR workspace requires a number 1-9\n");
		return;
	}
	char *end = NULL;
	long n = strtol(arg, &end, 10);
	if (*end != '\0' || n < 1 || n > SWEETS_WORKSPACE_COUNT) {
		fprintf(out, "ERR workspace out of range 1-9\n");
		return;
	}
	sweets_workspace_switch(
		compositor, sweets_output_current(compositor), (int)n - 1);
	fprintf(out, "OK\n");
}

static void cmd_focus(
	struct sweets_compositor *compositor, const char *arg, FILE *out) {
	if (arg != NULL && strcmp(arg, "next") == 0) {
		sweets_view_cycle_focus(compositor, +1);
	} else if (arg != NULL && strcmp(arg, "prev") == 0) {
		sweets_view_cycle_focus(compositor, -1);
	} else {
		fprintf(out, "ERR focus requires 'next' or 'prev'\n");
		return;
	}
	fprintf(out, "OK\n");
}

static void cmd_reload(struct sweets_compositor *compositor, FILE *out) {
	struct sweets_config *fresh = sweets_config_load(NULL);
	if (fresh == NULL) {
		fprintf(out, "ERR config reload failed; kept current\n");
		return;
	}
	sweets_config_destroy(compositor->config);
	compositor->config = fresh;
	sweets_output_apply_config(compositor);
	sweets_workspace_apply_config(compositor);
	fprintf(out, "OK\nconfig reloaded\n");
}

char *sweets_ipc_dispatch(
	struct sweets_compositor *compositor, const char *request) {
	char *buf = NULL;
	size_t size = 0;
	FILE *out = open_memstream(&buf, &size);
	if (out == NULL) {
		return NULL;
	}

	// Tokenize a private copy because strtok_r mutates input
	char line[1024];
	snprintf(line, sizeof(line), "%s", request);
	line[strcspn(line, "\r\n")] = '\0';

	char *save = NULL;
	const char *cmd = strtok_r(line, " \t", &save);
	const char *arg = strtok_r(NULL, " \t", &save);

	if (cmd == NULL) {
		fprintf(out, "ERR empty command\n");
	} else if (strcmp(cmd, "version") == 0) {
		fprintf(out, "OK\nsweets %s\n", SWEETS_VERSION);
	} else if (strcmp(cmd, "outputs") == 0) {
		print_outputs(compositor, out);
	} else if (strcmp(cmd, "workspaces") == 0) {
		print_workspaces(compositor, out);
	} else if (strcmp(cmd, "views") == 0) {
		print_views(compositor, out);
	} else if (strcmp(cmd, "workspace") == 0) {
		cmd_workspace(compositor, arg, out);
	} else if (strcmp(cmd, "focus") == 0) {
		cmd_focus(compositor, arg, out);
	} else if (strcmp(cmd, "close") == 0) {
		sweets_view_close(sweets_view_focused(compositor));
		fprintf(out, "OK\n");
	} else if (strcmp(cmd, "reload") == 0) {
		cmd_reload(compositor, out);
	} else if (strcmp(cmd, "quit") == 0) {
		fprintf(out, "OK\n");
		wl_display_terminate(compositor->wl_display);
	} else {
		fprintf(out, "ERR unknown command '%s'\n", cmd);
	}

	fclose(out);
	return buf;
}
