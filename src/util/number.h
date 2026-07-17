#ifndef SWEETS_UTIL_NUMBER_H
#define SWEETS_UTIL_NUMBER_H

#include <stdbool.h>

bool sweets_parse_int(const char *text, int *value);
bool sweets_parse_finite_double(const char *text, double *value);
bool sweets_round_to_int(double value, int *rounded);

#endif
