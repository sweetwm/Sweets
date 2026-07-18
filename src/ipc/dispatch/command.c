#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "config/reload.h"
#include "ipc/command/action.h"
#include "ipc/command/help.h"
#include "ipc/command/input.h"
#include "ipc/command/output.h"
#include "ipc/ipc.h"
#include "ipc/query/json.h"
#include "ipc/query/query.h"
#include "ipc/transport/protocol.h"
#include "output/output.h"
#include "shell/view/minimize.h"
#include "shell/view/view.h"
#include "workspace/workspace.h"

static void cmd_workspace(
	struct sweets_compositor *compositor, const char *arg, FILE *out) {
	int limit = compositor->config->workspace_limit;
	if (arg == NULL) {
		fprintf(out, "ERR workspace requires a number 1-%d\n", limit);
		return;
	}
	char *end = NULL;
	long n = strtol(arg, &end, 10);
	if (*end != '\0' || n < 1 || n > limit) {
		fprintf(out, "ERR workspace out of range 1-%d\n", limit);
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

// Zero-argument read queries
static bool dispatch_query(struct sweets_compositor *compositor,
	const char *cmd, bool json, FILE *out) {
	if (strcmp(cmd, "version") == 0) {
		if (json) {
			fprintf(out, "OK\n{\"version\":\"%s\"}\n",
				SWEETS_VERSION);
		} else {
			fprintf(out, "OK\nsweets %s\n", SWEETS_VERSION);
		}
	} else if (strcmp(cmd, "outputs") == 0) {
		json ? sweets_ipc_json_outputs(compositor, out)
		     : sweets_ipc_query_outputs(compositor, out);
	} else if (strcmp(cmd, "workspaces") == 0) {
		json ? sweets_ipc_json_workspaces(compositor, out)
		     : sweets_ipc_query_workspaces(compositor, out);
	} else if (strcmp(cmd, "views") == 0) {
		json ? sweets_ipc_json_views(compositor, out)
		     : sweets_ipc_query_views(compositor, out);
	} else if (strcmp(cmd, "inputs") == 0) {
		json ? sweets_ipc_json_inputs(compositor, out)
		     : sweets_ipc_query_inputs(compositor, out);
	} else if (strcmp(cmd, "config") == 0) {
		json ? sweets_ipc_json_config(compositor, out)
		     : sweets_ipc_query_config(compositor, out);
	} else if (strcmp(cmd, "config-sources") == 0) {
		json ? sweets_ipc_json_config_sources(compositor, out)
		     : sweets_ipc_query_config_sources(compositor, out);
	} else if (strcmp(cmd, "config-error") == 0) {
		json ? sweets_ipc_json_config_error(compositor, out)
		     : sweets_ipc_query_config_error(compositor, out);
	} else {
		return false;
	}
	return true;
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
	if (request == NULL) {
		fprintf(out, "ERR empty command\n");
		fclose(out);
		return buf;
	}
	size_t request_len = strnlen(request, SWEETS_IPC_MAX_REQUEST_SIZE + 1);
	if (request_len > SWEETS_IPC_MAX_REQUEST_SIZE) {
		fprintf(out, "ERR request too long\n");
		fclose(out);
		return buf;
	}
	char line[SWEETS_IPC_MAX_REQUEST_SIZE + 1];
	memcpy(line, request, request_len + 1);
	line[strcspn(line, "\r\n")] = '\0';

	char *save = NULL;
	const char *cmd = strtok_r(line, " \t", &save);
	// Leading --json/-j switches queries to their machine-readable form
	bool json = false;
	if (cmd != NULL &&
		(strcmp(cmd, "--json") == 0 || strcmp(cmd, "-j") == 0)) {
		json = true;
		cmd = strtok_r(NULL, " \t", &save);
	}
	const char *arg = strtok_r(NULL, " \t", &save);

	if (cmd == NULL) {
		fprintf(out, json ? "ERR --json requires a command\n"
				  : "ERR empty command\n");
	} else if (strcmp(cmd, "help") == 0 || strcmp(cmd, "commands") == 0) {
		sweets_ipc_cmd_help(arg, json, out);
	} else if (dispatch_query(compositor, cmd, json, out)) {
		// handled as a read query
	} else if (strcmp(cmd, "output") == 0) {
		sweets_ipc_cmd_output(compositor, arg, &save, json, out);
	} else if (strcmp(cmd, "input") == 0) {
		sweets_ipc_cmd_input(compositor, arg, save, json, out);
	} else if (strcmp(cmd, "action") == 0) {
		sweets_ipc_cmd_action(compositor, arg, &save, out);
	} else if (strcmp(cmd, "workspace") == 0) {
		cmd_workspace(compositor, arg, out);
	} else if (strcmp(cmd, "focus") == 0) {
		cmd_focus(compositor, arg, out);
	} else if (strcmp(cmd, "close") == 0) {
		sweets_view_close(sweets_view_focused(compositor));
		fprintf(out, "OK\n");
	} else if (strcmp(cmd, "minimize") == 0) {
		sweets_view_set_minimized(
			sweets_view_focused(compositor), true);
		fprintf(out, "OK\n");
	} else if (strcmp(cmd, "unminimize") == 0) {
		sweets_view_restore_last_minimized(compositor);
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
