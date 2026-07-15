#include <assert.h>
#include <stdio.h>
#include <string.h>

#include "util/json.h"

// Render one string through the writer into a fixed buffer for comparison
static void render(const char *in, char *buf, size_t cap) {
	FILE *out = fmemopen(buf, cap, "w");
	assert(out != NULL);
	sweets_json_write_string(out, in);
	fclose(out); // fmemopen null-terminates on close when space allows
}

static void test_plain(void) {
	char buf[64] = {0};
	render("foot", buf, sizeof(buf));
	assert(strcmp(buf, "\"foot\"") == 0);
}

static void test_null_is_empty_string(void) {
	char buf[64] = {0};
	render(NULL, buf, sizeof(buf));
	assert(strcmp(buf, "\"\"") == 0);
}

static void test_quotes_and_backslash(void) {
	char buf[64] = {0};
	render("a\"b\\c", buf, sizeof(buf));
	assert(strcmp(buf, "\"a\\\"b\\\\c\"") == 0);
}

static void test_whitespace_escapes(void) {
	char buf[64] = {0};
	render("l1\nl2\tt\r", buf, sizeof(buf));
	assert(strcmp(buf, "\"l1\\nl2\\tt\\r\"") == 0);
}

static void test_control_char_unicode(void) {
	char buf[64] = {0};
	// A bell (0x07) must become , not a raw byte
	render("x\x07y", buf, sizeof(buf));
	assert(strcmp(buf, "\"x\\u0007y\"") == 0);
}

static void test_utf8_passthrough(void) {
	char buf[64] = {0};
	// Multibyte UTF-8 (é) passes through unescaped
	render("caf\xC3\xA9", buf, sizeof(buf));
	assert(strcmp(buf, "\"caf\xC3\xA9\"") == 0);
}

int main(void) {
	test_plain();
	test_null_is_empty_string();
	test_quotes_and_backslash();
	test_whitespace_escapes();
	test_control_char_unicode();
	test_utf8_passthrough();
	return 0;
}
