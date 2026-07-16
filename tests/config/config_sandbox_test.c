#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

#include "config/config.h"

static struct sweets_config *load_source(const char *source) {
	char path[] = "/tmp/sweets-config-sandbox-test-XXXXXX";
	int fd = mkstemp(path);
	assert(fd >= 0);
	FILE *file = fdopen(fd, "w");
	assert(file != NULL);
	assert(fputs(source, file) >= 0);
	assert(fclose(file) == 0);

	struct sweets_config *config = sweets_config_load(path);
	assert(unlink(path) == 0);
	return config;
}

int main(void) {
	// os.exit must not kill the compositor
	assert(load_source("os.exit(0)\n") == NULL);

	// A runaway config aborts via the instruction budget instead of
	// wedging the event loop
	assert(load_source("while true do end\n") == NULL);

	struct sweets_config *stripped =
		load_source("assert(io == nil)\n"
			    "assert(package == nil)\n"
			    "assert(require == nil)\n"
			    "assert(debug == nil)\n"
			    "assert(dofile == nil)\n"
			    "assert(loadfile == nil)\n"
			    "assert(load == nil)\n"
			    "assert(os.execute == nil)\n"
			    "assert(os.exit == nil)\n"
			    "assert(os.setlocale == nil)\n"
			    "assert(os.remove == nil)\n"
			    "assert(os.rename == nil)\n"
			    "assert(os.tmpname == nil)\n");
	assert(stripped != NULL);
	sweets_config_destroy(stripped);

	struct sweets_config *allowed =
		load_source("assert(type(os.getenv) == 'function')\n"
			    "assert(type(os.time()) == 'number')\n"
			    "assert(type(os.date()) == 'string')\n"
			    "assert(math.floor(1.9) == 1)\n"
			    "assert(#table.pack(1, 2, 3) == 3)\n"
			    "assert(utf8.len('sweets') == 6)\n"
			    "local total = 0\n"
			    "for i = 1, 100000 do total = total + i end\n"
			    "assert(total > 0)\n"
			    "local inner = tonumber(string.format('%d', 8))\n"
			    "sweets.gaps({ inner = inner })\n");
	assert(allowed != NULL);
	assert(allowed->gap_inner == 8);
	sweets_config_destroy(allowed);

	printf("config sandbox tests passed\n");
	return 0;
}
