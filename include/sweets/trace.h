#ifndef SWEETS_TRACE_H
#define SWEETS_TRACE_H

#include <stdbool.h>

bool sweets_trace_reveal_enabled(void);
void sweets_trace_reveal(const char *fmt, ...);

#endif
