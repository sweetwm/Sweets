#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "ipc/command/help.h"

// Render a help invocation into a heap buffer for inspection
static char *render(const char *name, bool json) {
	char *buf = NULL;
	size_t size = 0;
	FILE *out = open_memstream(&buf, &size);
	assert(out != NULL);
	sweets_ipc_cmd_help(name, json, out);
	fclose(out);
	return buf;
}

static void test_full_list(void) {
	char *s = render(NULL, false);
	assert(strncmp(s, "OK\n", 3) == 0);
	// a representative spread of commands must be present
	assert(strstr(s, "version") != NULL);
	assert(strstr(s, "action <name> [arg]") != NULL);
	assert(strstr(s, "subscribe <events...>") != NULL);
	assert(strstr(s, "quit") != NULL);
	free(s);
}

static void test_filter_one(void) {
	char *s = render("output", false);
	assert(strncmp(s, "OK\n", 3) == 0);
	// all three output forms, and nothing from an unrelated command
	assert(strstr(s, "output <name>") != NULL);
	assert(strstr(s, "output all power") != NULL);
	assert(strstr(s, "subscribe") == NULL);
	free(s);
}

static void test_unknown_is_error(void) {
	char *s = render("bogus", false);
	assert(strncmp(s, "ERR", 3) == 0);
	free(s);

	// unknown is an error in JSON mode too (not an empty array)
	char *j = render("bogus", true);
	assert(strncmp(j, "ERR", 3) == 0);
	free(j);
}

static void test_json_shape(void) {
	char *s = render(NULL, true);
	// status line then a JSON array of objects with the expected keys
	assert(strncmp(s, "OK\n[", 4) == 0);
	assert(strstr(s, "\"name\":") != NULL);
	assert(strstr(s, "\"usage\":") != NULL);
	assert(strstr(s, "\"summary\":") != NULL);
	assert(strstr(s, "]\n") != NULL);
	free(s);
}

int main(void) {
	test_full_list();
	test_filter_one();
	test_unknown_is_error();
	test_json_shape();
	return 0;
}
