#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "compositor.h"
#include "config/reload.h"
#include "ipc/ipc.h"
#include "ipc/output_command.h"
#include "ipc/query.h"
#include "output.h"
#include "shell/view.h"
#include "workspace/workspace.h"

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
	if (!sweets_config_reload(compositor)) {
		fprintf(out, "ERR config reload failed; kept current\n");
		return;
	}
	fprintf(out, "OK\nconfig reloaded\n");
}

static void cmd_input(struct sweets_compositor *compositor, const char *arg,
	const char *rest, FILE *out) {
	if (arg == NULL) {
		sweets_ipc_query_input(compositor, NULL, out);
		return;
	}
	char match[512];
	snprintf(match, sizeof(match), "%s", arg);
	if (rest != NULL) {
		while (*rest == ' ' || *rest == '\t') {
			rest++;
		}
		if (*rest != '\0') {
			size_t len = strlen(match);
			snprintf(match + len, sizeof(match) - len, " %s", rest);
		}
	}
	sweets_ipc_query_input(compositor, match, out);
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
		sweets_ipc_query_outputs(compositor, out);
	} else if (strcmp(cmd, "output") == 0) {
		sweets_ipc_cmd_output(compositor, arg, &save, out);
	} else if (strcmp(cmd, "workspaces") == 0) {
		sweets_ipc_query_workspaces(compositor, out);
	} else if (strcmp(cmd, "views") == 0) {
		sweets_ipc_query_views(compositor, out);
	} else if (strcmp(cmd, "inputs") == 0) {
		sweets_ipc_query_inputs(compositor, out);
	} else if (strcmp(cmd, "input") == 0) {
		cmd_input(compositor, arg, save, out);
	} else if (strcmp(cmd, "config") == 0) {
		sweets_ipc_query_config(compositor, out);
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
