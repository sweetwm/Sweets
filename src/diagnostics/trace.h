#ifndef SWEETS_TRACE_H
#define SWEETS_TRACE_H

#include <stdbool.h>

bool sweets_trace_reveal_enabled(void);
void sweets_trace_reveal(const char *fmt, ...);

bool sweets_trace_focus_enabled(void);
void sweets_trace_focus(const char *fmt, ...);

bool sweets_trace_cursor_enabled(void);
void sweets_trace_cursor(const char *fmt, ...);

#endif
