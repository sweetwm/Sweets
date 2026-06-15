#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
#include <wlr/types/wlr_keyboard.h>

#include "sweets/config.h"

static struct sweets_config *load_source(const char *source) {
	char path[] = "/tmp/sweets-config-test-XXXXXX";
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

static bool close_enough(float actual, float expected) {
	float difference = actual - expected;
	if (difference < 0.0f) {
		difference = -difference;
	}
	return difference < 0.001f;
}

static void test_separate_config_sections(void) {
	struct sweets_config *config = load_source(
		"sweets.general({ mod_key = 'ALT' })\n"
		"sweets.layout({ master = 60, new_window = 'stack' })\n"
		"sweets.gaps({ inner = 6, outer = 12, smart = true })\n"
		"sweets.border({ width = 4, focused = '#11223344', "
		"unfocused = 'AABBCC' })\n");
	assert(config != NULL);
	assert(config->mod_key == WLR_MODIFIER_ALT);
	assert(config->gap_inner == 6);
	assert(config->gap_outer == 12);
	assert(config->smart_gaps);
	assert(config->master_percent == 60);
	assert(config->new_window == SWEETS_NEW_WINDOW_STACK);
	assert(config->border_width == 4);
	assert(close_enough(config->border_focused[0], 0x11 / 255.0f));
	assert(close_enough(config->border_focused[1], 0x22 / 255.0f));
	assert(close_enough(config->border_focused[2], 0x33 / 255.0f));
	assert(close_enough(config->border_focused[3], 0x44 / 255.0f));
	assert(close_enough(config->border_unfocused[0], 0xAA / 255.0f));
	assert(close_enough(config->border_unfocused[1], 0xBB / 255.0f));
	assert(close_enough(config->border_unfocused[2], 0xCC / 255.0f));
	assert(close_enough(config->border_unfocused[3], 1.0f));
	sweets_config_destroy(config);
}

static void test_rejects_misplaced_and_invalid_fields(void) {
	assert(load_source("sweets.layout({ border = 3 })\n") == NULL);
	assert(load_source("sweets.layout({ gaps = 8 })\n") == NULL);
	assert(load_source("sweets.gaps({ smart = 1 })\n") == NULL);
	assert(load_source("sweets.gaps({ inner = -1 })\n") == NULL);
	assert(load_source("sweets.gaps({ outer = 4097 })\n") == NULL);
	assert(load_source("sweets.border({ border_focused = '#ffffff' })\n") ==
		NULL);
	assert(load_source("sweets.border({ width = 65 })\n") == NULL);
	assert(load_source("sweets.layout({ master = 0 })\n") == NULL);
	assert(load_source("sweets.general({ mod_key = 42 })\n") == NULL);
}

int main(void) {
	test_separate_config_sections();
	test_rejects_misplaced_and_invalid_fields();
	return 0;
}
