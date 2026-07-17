// realpath() needs the XSI/default feature set, not just _POSIX_C_SOURCE
#define _DEFAULT_SOURCE // NOLINT(bugprone-reserved-identifier)

#include <assert.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "config/config.h"
#include "config/loader/loader_internal.h"
#include "config/model/internal.h"

struct failure_gate {
	size_t fail_at;
	size_t calls;
};

static bool allow_allocation(void *data) {
	struct failure_gate *gate = data;
	return gate->calls++ != gate->fail_at;
}

static struct sweets_config *create_empty_config(void) {
	struct sweets_config *config = calloc(1, sizeof(*config));
	assert(config != NULL);
	return config;
}

static void assert_loader_unpublished(const struct config_loader *loader) {
	assert(loader->included_count == 0);
	assert(loader->dir_depth == 0);
	assert(loader->config->source_count == 0);
}

static void test_each_allocation_failure_rolls_back(const char *path) {
	for (size_t fail_at = 0; fail_at < 5; fail_at++) {
		struct sweets_config *config = create_empty_config();
		struct failure_gate gate = {.fail_at = fail_at};
		struct config_loader loader = {
			.config = config,
			.allocation_allowed = allow_allocation,
			.allocation_data = &gate,
		};

		assert(!sweets_config_loader_enter_root(&loader, path));
		assert(gate.calls == fail_at + 1);
		assert_loader_unpublished(&loader);
		sweets_config_loader_include_finish(&loader);
		assert(loader.included == NULL);
		assert(loader.dir_stack == NULL);

		loader.allocation_allowed = NULL;
		assert(sweets_config_loader_enter_root(&loader, path));
		assert(loader.included_count == 1);
		assert(loader.dir_depth == 1);
		assert(config->source_count == 1);
		assert(strcmp(loader.included[0], path) == 0);
		assert(strcmp(config->sources[0], path) == 0);

		sweets_config_loader_leave(&loader);
		sweets_config_loader_include_finish(&loader);
		assert(loader.included == NULL);
		assert(loader.dir_stack == NULL);
		sweets_config_destroy(config);
	}
}

int main(void) {
	char path[] = "/tmp/sweets-include-ownership-XXXXXX";
	int fd = mkstemp(path);
	assert(fd >= 0);
	assert(close(fd) == 0);

	test_each_allocation_failure_rolls_back(path);

	assert(unlink(path) == 0);
	return 0;
}
