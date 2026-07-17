#include <assert.h>
#include <limits.h>
#include <math.h>
#include <stddef.h>

#include "util/number.h"

int main(void) {
	double number = 0.0;
	assert(sweets_parse_finite_double("0", &number));
	assert(number == 0.0);
	assert(sweets_parse_finite_double("-1.25", &number));
	assert(number == -1.25);
	assert(!sweets_parse_finite_double(NULL, &number));
	assert(!sweets_parse_finite_double("", &number));
	assert(!sweets_parse_finite_double("1x", &number));
	assert(!sweets_parse_finite_double("nan", &number));
	assert(!sweets_parse_finite_double("inf", &number));
	assert(!sweets_parse_finite_double("-inf", &number));
	assert(!sweets_parse_finite_double("1e9999", &number));
	assert(!sweets_parse_finite_double("-1e9999", &number));
	assert(!sweets_parse_finite_double("1e-9999", &number));

	int integer = 0;
	assert(sweets_parse_int("-42", &integer));
	assert(integer == -42);
	assert(!sweets_parse_int(NULL, &integer));
	assert(!sweets_parse_int("", &integer));
	assert(!sweets_parse_int("2.5", &integer));
	assert(!sweets_parse_int("999999999999999999999", &integer));

	assert(sweets_round_to_int(1.49, &integer));
	assert(integer == 1);
	assert(sweets_round_to_int(1.5, &integer));
	assert(integer == 2);
	assert(sweets_round_to_int(-1.5, &integer));
	assert(integer == -2);
	assert(!sweets_round_to_int(NAN, &integer));
	assert(!sweets_round_to_int(INFINITY, &integer));
	assert(!sweets_round_to_int((double)INT_MAX + 1.0, &integer));
	assert(!sweets_round_to_int((double)INT_MIN - 1.0, &integer));
	return 0;
}
