#include <assert.h>
#include <stdbool.h>
#include <stddef.h>

#include "output/transaction.h"

struct test_state {
	enum sweets_output_transaction_step fail_at;
	bool active[SWEETS_OUTPUT_STEP_COUNT];
	enum sweets_output_transaction_step destroyed[SWEETS_OUTPUT_STEP_COUNT];
	size_t create_count;
	size_t destroy_count;
	size_t publish_count;
	bool frame_listener;
	bool listed;
	bool active_output;
	bool management_published;
};

static bool create_step(void *data, enum sweets_output_transaction_step step) {
	struct test_state *state = data;
	state->create_count++;
	if (step == state->fail_at) {
		return false;
	}
	assert(!state->active[step]);
	state->active[step] = true;
	return true;
}

static void destroy_step(void *data, enum sweets_output_transaction_step step) {
	struct test_state *state = data;
	assert(state->active[step]);
	state->active[step] = false;
	state->destroyed[state->destroy_count++] = step;
}

static void publish(void *data) {
	struct test_state *state = data;
	for (size_t i = 0; i < SWEETS_OUTPUT_STEP_COUNT; i++) {
		assert(state->active[i]);
	}
	state->publish_count++;
	state->frame_listener = true;
	state->listed = true;
	state->active_output = true;
	state->management_published = true;
}

static const struct sweets_output_transaction_ops ops = {
	.create = create_step,
	.destroy = destroy_step,
	.publish = publish,
};

static void assert_no_resources(const struct test_state *state) {
	for (size_t i = 0; i < SWEETS_OUTPUT_STEP_COUNT; i++) {
		assert(!state->active[i]);
	}
}

static void assert_not_published(const struct test_state *state) {
	assert(state->publish_count == 0);
	assert(!state->frame_listener);
	assert(!state->listed);
	assert(!state->active_output);
	assert(!state->management_published);
}

static void test_each_failure_rolls_back(void) {
	for (enum sweets_output_transaction_step failed =
			SWEETS_OUTPUT_STEP_ALLOCATE;
		failed < SWEETS_OUTPUT_STEP_COUNT; failed++) {
		struct test_state state = {.fail_at = failed};
		assert(!sweets_output_transaction_execute(&ops, &state));
		assert_not_published(&state);
		assert(state.create_count == (size_t)failed + 1);
		assert(state.destroy_count == (size_t)failed);
		assert_no_resources(&state);
		for (size_t i = 0; i < state.destroy_count; i++) {
			enum sweets_output_transaction_step expected =
				(enum sweets_output_transaction_step)(
					(int)failed - 1 - (int)i);
			assert(state.destroyed[i] == expected);
		}
	}
}

static void test_success_publishes_once(void) {
	struct test_state state = {.fail_at = SWEETS_OUTPUT_STEP_COUNT};
	assert(sweets_output_transaction_execute(&ops, &state));
	assert(state.publish_count == 1);
	assert(state.frame_listener);
	assert(state.listed);
	assert(state.active_output);
	assert(state.management_published);
	assert(state.create_count == SWEETS_OUTPUT_STEP_COUNT);
	assert(state.destroy_count == 0);
}

static void test_invalid_operations_fail_closed(void) {
	struct test_state state = {0};
	assert(!sweets_output_transaction_execute(NULL, &state));
	struct sweets_output_transaction_ops invalid = ops;
	invalid.publish = NULL;
	assert(!sweets_output_transaction_execute(&invalid, &state));
	assert(state.create_count == 0);
	assert_not_published(&state);
}

int main(void) {
	test_each_failure_rolls_back();
	test_success_publishes_once();
	test_invalid_operations_fail_closed();
	return 0;
}
