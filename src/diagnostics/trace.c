#include "diagnostics/trace.h"

#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <wlr/util/log.h>

bool sweets_trace_reveal_enabled(void) {
	static int enabled = -1;
	if (enabled < 0) {
		const char *env = getenv("SWEETS_TRACE_REVEAL");
		enabled = env != NULL && env[0] != '\0' && env[0] != '0';
	}
	return enabled;
}

void sweets_trace_reveal(const char *fmt, ...) {
	if (!sweets_trace_reveal_enabled()) {
		return;
	}

	char message[512];
	va_list args;
	va_start(args, fmt);
	vsnprintf(message, sizeof(message), fmt, args);
	va_end(args);

	wlr_log(WLR_INFO, "reveal: %s", message);
}

bool sweets_trace_focus_enabled(void) {
	static int enabled = -1;
	if (enabled < 0) {
		const char *env = getenv("SWEETS_TRACE_FOCUS");
		enabled = env != NULL && env[0] != '\0' && env[0] != '0';
	}
	return enabled;
}

void sweets_trace_focus(const char *fmt, ...) {
	if (!sweets_trace_focus_enabled()) {
		return;
	}

	char message[512];
	va_list args;
	va_start(args, fmt);
	vsnprintf(message, sizeof(message), fmt, args);
	va_end(args);

	wlr_log(WLR_INFO, "focus: %s", message);
}

bool sweets_trace_cursor_enabled(void) {
	static int enabled = -1;
	if (enabled < 0) {
		const char *env = getenv("SWEETS_TRACE_CURSOR");
		enabled = env != NULL && env[0] != '\0' && env[0] != '0';
	}
	return enabled;
}

void sweets_trace_cursor(const char *fmt, ...) {
	if (!sweets_trace_cursor_enabled()) {
		return;
	}

	char message[512];
	va_list args;
	va_start(args, fmt);
	vsnprintf(message, sizeof(message), fmt, args);
	va_end(args);

	wlr_log(WLR_INFO, "cursor: %s", message);
}
