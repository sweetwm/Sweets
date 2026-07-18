#include "ipc/command/commands.h"

#include <stdbool.h>
#include <stdio.h>
#include <string.h>

#include "input/libinput/config.h"
#include "ipc/input/match.h"
#include "ipc/query/json.h"
#include "ipc/query/query.h"

#define SWEETS_INPUT_TOKENS_MAX 64

static bool is_input_setting(const char *value) {
	return strcmp(value, "tap") == 0 || strcmp(value, "tap_drag") == 0 ||
	       strcmp(value, "tap_drag_lock") == 0 ||
	       strcmp(value, "natural_scroll") == 0 ||
	       strcmp(value, "left_handed") == 0 ||
	       strcmp(value, "middle_emulation") == 0 ||
	       strcmp(value, "disable_while_typing") == 0 ||
	       strcmp(value, "accel_speed") == 0 ||
	       strcmp(value, "accel_profile") == 0;
}

static void input_match_error(enum sweets_ipc_input_match_status status,
	const char *name, FILE *out) {
	if (status == SWEETS_IPC_INPUT_MATCH_NONE) {
		fprintf(out, "ERR no input matching '%s'\n", name);
	} else {
		fprintf(out,
			"ERR multiple inputs match '%s'; use a more specific "
			"substring\n",
			name);
	}
}

static void input_runtime_error(enum sweets_libinput_runtime_status status,
	const char *setting, const char *value, FILE *out) {
	switch (status) {
	case SWEETS_LIBINPUT_RUNTIME_NOT_POINTER:
		fprintf(out, "ERR input is not a physical libinput pointer\n");
		break;
	case SWEETS_LIBINPUT_RUNTIME_UNKNOWN_SETTING:
		fprintf(out, "ERR unknown input setting '%s'\n", setting);
		break;
	case SWEETS_LIBINPUT_RUNTIME_INVALID_VALUE:
		fprintf(out, "ERR invalid value '%s' for %s\n", value, setting);
		break;
	case SWEETS_LIBINPUT_RUNTIME_UNSUPPORTED:
		fprintf(out, "ERR %s is not supported by this input\n",
			setting);
		break;
	case SWEETS_LIBINPUT_RUNTIME_OK:
		break;
	}
}

static void cmd_set_input(struct sweets_compositor *compositor,
	char *const *tokens, size_t count, FILE *out) {
	char name[1024] = {0};
	for (size_t i = 0; i < count - 2; i++) {
		size_t used = strlen(name);
		snprintf(name + used, sizeof(name) - used, "%s%s",
			i > 0 ? " " : "", tokens[i]);
	}

	struct sweets_ipc_input_match match = {0};
	enum sweets_ipc_input_match_status match_status =
		sweets_ipc_find_input(compositor, name, &match);
	if (match_status != SWEETS_IPC_INPUT_MATCH_ONE) {
		input_match_error(match_status, name, out);
		return;
	}

	const char *setting = tokens[count - 2];
	const char *value = tokens[count - 1];
	enum sweets_libinput_runtime_status status =
		sweets_libinput_set_runtime_option(
			match.device, setting, value);
	if (status != SWEETS_LIBINPUT_RUNTIME_OK) {
		input_runtime_error(status, setting, value, out);
		return;
	}
	fprintf(out, "OK\n");
}

void sweets_ipc_cmd_input(struct sweets_compositor *compositor,
	const char *name, const char *rest, bool json, FILE *out) {
	if (name == NULL) {
		sweets_ipc_query_input(compositor, NULL, out);
		return;
	}

	char request[1024];
	snprintf(request, sizeof(request), "%s%s%s", name,
		rest != NULL && *rest != '\0' ? " " : "",
		rest != NULL ? rest : "");
	char *tokens[SWEETS_INPUT_TOKENS_MAX];
	size_t count = 0;
	char *save = NULL;
	char *token = strtok_r(request, " \t", &save);
	while (token != NULL) {
		if (count == SWEETS_INPUT_TOKENS_MAX) {
			fprintf(out,
				"ERR input command has too many arguments\n");
			return;
		}
		tokens[count++] = token;
		token = strtok_r(NULL, " \t", &save);
	}
	if (count >= 3 && is_input_setting(tokens[count - 2])) {
		cmd_set_input(compositor, tokens, count, out);
		return;
	}

	char match[1024] = {0};
	for (size_t i = 0; i < count; i++) {
		size_t used = strlen(match);
		snprintf(match + used, sizeof(match) - used, "%s%s",
			i > 0 ? " " : "", tokens[i]);
	}
	if (json) {
		sweets_ipc_json_input(compositor, match, out);
	} else {
		sweets_ipc_query_input(compositor, match, out);
	}
}
