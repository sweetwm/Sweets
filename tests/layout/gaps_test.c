#include <assert.h>

#include "config/config.h"
#include "layout/geometry/gaps.h"

static void test_smart_outer_gap(void) {
	struct sweets_config config = {
		.gap_inner = 5,
		.gap_outer = 10,
		.smart_gaps = true,
	};

	struct sweets_resolved_gaps one = sweets_gaps_resolve(&config, 1);
	assert(one.inner == 5);
	assert(one.outer == 0);

	struct sweets_resolved_gaps two = sweets_gaps_resolve(&config, 2);
	assert(two.inner == 5);
	assert(two.outer == 10);
}

static void test_disabled_smart_gap(void) {
	struct sweets_config config = {
		.gap_inner = 5,
		.gap_outer = 10,
		.smart_gaps = false,
	};

	struct sweets_resolved_gaps one = sweets_gaps_resolve(&config, 1);
	assert(one.inner == 5);
	assert(one.outer == 10);
}

int main(void) {
	test_smart_outer_gap();
	test_disabled_smart_gap();
	return 0;
}
