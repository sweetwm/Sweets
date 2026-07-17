#include "util/number.h"

#include <errno.h>
#include <limits.h>
#include <math.h>
#include <stdlib.h>

bool sweets_parse_int(const char *text, int *value) {
	if (text == NULL || value == NULL) {
		return false;
	}
	errno = 0;
	char *end = NULL;
	long parsed = strtol(text, &end, 10);
	if (errno != 0 || end == text || *end != '\0' || parsed < INT_MIN ||
		parsed > INT_MAX) {
		return false;
	}
	*value = (int)parsed;
	return true;
}

bool sweets_parse_finite_double(const char *text, double *value) {
	if (text == NULL || value == NULL) {
		return false;
	}
	errno = 0;
	char *end = NULL;
	double parsed = strtod(text, &end);
	if (errno != 0 || end == text || *end != '\0' || !isfinite(parsed)) {
		return false;
	}
	*value = parsed;
	return true;
}

bool sweets_round_to_int(double value, int *rounded) {
	if (rounded == NULL || !isfinite(value)) {
		return false;
	}
	double result = round(value);
	if (result < INT_MIN || result > INT_MAX) {
		return false;
	}
	*rounded = (int)result;
	return true;
}
