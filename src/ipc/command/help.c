#include "ipc/command/commands.h"

#include <string.h>

#include "util/util.h"

struct command_doc {
	const char *name;    // first token, used for `help <name>` lookup
	const char *usage;   // full invocation form
	const char *summary; // one-line description
};

static const struct command_doc commands[] = {
	{"help", "help [command]", "list commands, or detail one"},
	{"version", "version", "print the compositor version"},
	{"outputs", "outputs", "list connected outputs"},
	{"output", "output <name>", "show one output's geometry"},
	{"output", "output <name> <prop> <value>",
		"set "
		"scale|mode|position|transform|power|enabled|adaptive_sync"},
	{"output", "output all power <on|off>", "power all outputs on or off"},
	{"workspaces", "workspaces", "list active and non-empty workspaces"},
	{"views", "views", "list windows"},
	{"inputs", "inputs", "list input devices"},
	{"input", "input <name>", "show one input device"},
	{"input", "input <name> <setting> <value>",
		"change a libinput pointer setting"},
	{"action", "action <name> [arg]", "run a window-manager action"},
	{"workspace", "workspace <1-N>",
		"switch the current output's workspace"},
	{"focus", "focus <next|prev>", "cycle window focus"},
	{"close", "close", "close the focused window"},
	{"minimize", "minimize", "minimize the focused window"},
	{"unminimize", "unminimize", "restore the last minimized window"},
	{"config", "config", "show active general/layout settings"},
	{"config-sources", "config-sources", "list loaded config files"},
	{"config-error", "config-error", "show the last config error, if any"},
	{"reload", "reload", "reload the Lua config"},
	{"subscribe", "subscribe <events...>",
		"stream events (focus view workspace layout title all)"},
	{"quit", "quit", "exit the compositor"},
};

static const size_t command_count = sizeof(commands) / sizeof(commands[0]);

static void help_text(const char *name, FILE *out) {
	fprintf(out, "OK\n");
	for (size_t i = 0; i < command_count; i++) {
		if (name != NULL && strcmp(commands[i].name, name) != 0) {
			continue;
		}
		fprintf(out, "  %-32s %s\n", commands[i].usage,
			commands[i].summary);
	}
	if (name == NULL) {
		fprintf(out, "Prefix a read query with -j for JSON output.\n");
	}
}

static void help_json(const char *name, FILE *out) {
	fprintf(out, "OK\n[");
	bool first = true;
	for (size_t i = 0; i < command_count; i++) {
		if (name != NULL && strcmp(commands[i].name, name) != 0) {
			continue;
		}
		fprintf(out, "%s{\"name\":", first ? "" : ",");
		first = false;
		sweets_json_write_string(out, commands[i].name);
		fprintf(out, ",\"usage\":");
		sweets_json_write_string(out, commands[i].usage);
		fprintf(out, ",\"summary\":");
		sweets_json_write_string(out, commands[i].summary);
		fprintf(out, "}");
	}
	fprintf(out, "]\n");
}

static bool command_known(const char *name) {
	for (size_t i = 0; i < command_count; i++) {
		if (strcmp(commands[i].name, name) == 0) {
			return true;
		}
	}
	return false;
}

void sweets_ipc_cmd_help(const char *name, bool json, FILE *out) {
	if (name != NULL && !command_known(name)) {
		fprintf(out, "ERR no such command '%s'\n", name);
		return;
	}
	if (json) {
		help_json(name, out);
	} else {
		help_text(name, out);
	}
}
