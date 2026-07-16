#ifndef SWEETS_UTIL_JSON_H
#define SWEETS_UTIL_JSON_H

#include <stdbool.h>
#include <stdio.h>

void sweets_json_write_string(FILE *out, const char *s);

// "true"/"false" literal for hand-built JSON
const char *sweets_json_bool(bool value);

#endif
