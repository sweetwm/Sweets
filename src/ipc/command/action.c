#include "ipc/command/commands.h"

#include <stdlib.h>
#include <string.h>
#include <strings.h>

#include "action/action.h"
#include "compositor/compositor.h"
#include "config/binding.h"
#include "config/config.h"
#include "layout/registry.h"

// Consume the rest of the tokenizer buffer as a single argument (spawn command)
static char *rest_of_line(char **save) {
	char *rest = *save;
	while (*rest == ' ' || *rest == '\t') {
		rest++;
	}
	return *rest != '\0' ? rest : NULL;
}

static bool parse_workspace_arg(struct sweets_compositor *compositor,
	char **save, int *arg, FILE *out) {
	int limit = compositor->config->workspace_limit;
	const char *tok = strtok_r(NULL, " \t", save);
	if (tok == NULL) {
		fprintf(out, "ERR action requires a workspace number 1-%d\n",
			limit);
		return false;
	}
	char *end = NULL;
	long n = strtol(tok, &end, 10);
	if (*end != '\0' || n < 1 || n > limit) {
		fprintf(out, "ERR workspace out of range 1-%d\n", limit);
		return false;
	}
	*arg = (int)n - 1;
	return true;
}

static bool parse_layout_arg(char **save, int *arg, FILE *out) {
	const char *tok = strtok_r(NULL, " \t", save);
	enum sweets_layout_kind kind;
	if (tok == NULL || !sweets_layout_kind_from_name(tok, &kind)) {
		fprintf(out,
			"ERR action layout requires a valid layout name\n");
		return false;
	}
	*arg = (int)kind;
	return true;
}

static bool parse_cycle_dir_arg(char **save, int *arg, FILE *out) {
	const char *tok = strtok_r(NULL, " \t", save);
	if (tok == NULL || strcasecmp(tok, "next") == 0 ||
		strcasecmp(tok, "forward") == 0) {
		*arg = 1; // forward by default
		return true;
	}
	if (strcasecmp(tok, "prev") == 0 || strcasecmp(tok, "previous") == 0 ||
		strcasecmp(tok, "backward") == 0) {
		*arg = -1;
		return true;
	}
	fprintf(out, "ERR cycle_layout direction must be 'next' or 'prev'\n");
	return false;
}

static bool parse_master_arg(char **save, int *arg, FILE *out) {
	const char *tok = strtok_r(NULL, " \t", save);
	enum sweets_master_position pos;
	if (tok == NULL || !sweets_master_position_from_name(tok, &pos)) {
		fprintf(out,
			"ERR action master_position requires left|right|top|"
			"bottom\n");
		return false;
	}
	*arg = (int)pos;
	return true;
}

void sweets_ipc_cmd_action(struct sweets_compositor *compositor,
	const char *name, char **save, FILE *out) {
	if (name == NULL) {
		fprintf(out, "ERR action requires a name\n");
		return;
	}
	enum sweets_action action = sweets_action_from_name(name);
	if (action == SWEETS_ACTION_NONE) {
		fprintf(out, "ERR unknown action '%s'\n", name);
		return;
	}

	int arg = 0;
	const char *spawn_command = NULL;
	switch (action) {
	case SWEETS_ACTION_SPAWN:
		spawn_command = rest_of_line(save);
		if (spawn_command == NULL) {
			fprintf(out, "ERR spawn requires a command\n");
			return;
		}
		break;
	case SWEETS_ACTION_WORKSPACE_SWITCH:
	case SWEETS_ACTION_WORKSPACE_MOVE:
		if (!parse_workspace_arg(compositor, save, &arg, out)) {
			return;
		}
		break;
	case SWEETS_ACTION_LAYOUT_SET:
		if (!parse_layout_arg(save, &arg, out)) {
			return;
		}
		break;
	case SWEETS_ACTION_LAYOUT_CYCLE:
	case SWEETS_ACTION_TAB_CYCLE:
	case SWEETS_ACTION_TAB_MOVE:
		if (!parse_cycle_dir_arg(save, &arg, out)) {
			return;
		}
		break;
	case SWEETS_ACTION_MASTER_POSITION_SET:
		if (!parse_master_arg(save, &arg, out)) {
			return;
		}
		break;
	default:
		break;
	}

	sweets_action_run(compositor, action, arg, spawn_command);
	fprintf(out, "OK\n");
}
