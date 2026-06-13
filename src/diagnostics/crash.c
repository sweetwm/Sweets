#include "sweets/crash.h"

// Under AddressSanitizer, leave fatal-signal handling to ASan: its reports are
// far more useful, and our handlers would run first and hide them. The whole
// handler is compiled out so it never overrides ASan and never warns as unused
#if defined(__SANITIZE_ADDRESS__) ||                                           \
	(defined(__has_feature) && __has_feature(address_sanitizer))
#define SWEETS_UNDER_ASAN 1
#endif

#ifndef SWEETS_UNDER_ASAN

#include <execinfo.h>
#include <signal.h>
#include <stddef.h>
#include <string.h>
#include <unistd.h>

#include "sweets/log.h"

#define SWEETS_CRASH_FRAMES 64

// Only async-signal-safe calls are allowed in the handler: write(),
// backtrace(), and backtrace_symbols_fd(). No wlr_log/malloc/stdio
static void write_fd(int fd, const char *str) {
	write(fd, str, strlen(str));
}

static const char *signal_name(int sig) {
	switch (sig) {
	case SIGSEGV:
		return "SIGSEGV (invalid memory access)";
	case SIGABRT:
		return "SIGABRT (abort)";
	case SIGBUS:
		return "SIGBUS (bus error)";
	case SIGFPE:
		return "SIGFPE (arithmetic error)";
	case SIGILL:
		return "SIGILL (illegal instruction)";
	default:
		return "unknown signal";
	}
}

static void dump(int fd, int sig, void *const *frames, int count) {
	write_fd(fd, "\n=== Sweets crashed ===\nsignal: ");
	write_fd(fd, signal_name(sig));
	write_fd(fd, "\nbacktrace:\n");
	backtrace_symbols_fd(frames, count, fd);
	write_fd(fd, "=== end backtrace ===\n");
}

static void handle_fatal(int sig) {
	void *frames[SWEETS_CRASH_FRAMES];
	int count = backtrace(frames, SWEETS_CRASH_FRAMES);

	dump(STDERR_FILENO, sig, frames, count);
	// Persist the backtrace to the log file too, if one is open
	int log_fd = sweets_log_fd();
	if (log_fd >= 0 && log_fd != STDERR_FILENO) {
		dump(log_fd, sig, frames, count);
	}

	// SA_RESETHAND restored the default disposition before the handler ran,
	// so re-raising performs the default action (core dump / exit status)
	raise(sig);
}

void sweets_crash_handler_init(void) {
	// Prime lazy resolution of backtrace's helpers so the handler does not
	// have to dlopen libgcc while already crashing
	void *frames[1];
	backtrace(frames, 1);

	struct sigaction action = {0};
	action.sa_handler = handle_fatal;
	action.sa_flags = SA_RESETHAND | SA_NODEFER;
	sigemptyset(&action.sa_mask);

	const int signals[] = {SIGSEGV, SIGABRT, SIGBUS, SIGFPE, SIGILL};
	for (size_t i = 0; i < sizeof(signals) / sizeof(signals[0]); i++) {
		sigaction(signals[i], &action, NULL);
	}
}

#else

void sweets_crash_handler_init(void) {
	// No-op under ASan.
}

#endif
