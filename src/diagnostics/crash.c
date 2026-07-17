#include "diagnostics/crash.h"

// ASan owns fatal signals so its reports remain authoritative
#if defined(__SANITIZE_ADDRESS__) ||                                           \
	(defined(__has_feature) && __has_feature(address_sanitizer))
#define SWEETS_UNDER_ASAN 1
#endif

#ifndef SWEETS_UNDER_ASAN

#include <errno.h>
#include <signal.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <unistd.h>

#define SWEETS_CRASH_STACK_SIZE (64U * 1024U)

static union {
	max_align_t alignment;
	unsigned char bytes[SWEETS_CRASH_STACK_SIZE];
} crash_stack;

static volatile sig_atomic_t crash_log_fd = -1;
static volatile sig_atomic_t handling_fatal;

struct signal_text {
	const char *data;
	size_t length;
};

static const char crash_prefix[] = "\n=== Sweets fatal signal ===\nsignal: ";
static const char crash_suffix[] =
	"\nNo in-process backtrace was attempted because unwinding is not "
	"signal-safe.\n"
	"Inspect the core dump with a debugger for full stack information.\n";

static void write_all(int fd, const char *data, size_t length) {
	size_t offset = 0;
	while (offset < length) {
		ssize_t written = write(fd, data + offset, length - offset);
		if (written > 0) {
			offset += (size_t)written;
			continue;
		}
		if (written < 0 && errno == EINTR) {
			continue;
		}
		break;
	}
}

static struct signal_text signal_text(int signal) {
	static const char segv[] = "SIGSEGV (invalid memory access)";
	static const char abrt[] = "SIGABRT (abort)";
	static const char bus[] = "SIGBUS (bus error)";
	static const char fpe[] = "SIGFPE (arithmetic error)";
	static const char ill[] = "SIGILL (illegal instruction)";
	static const char unknown[] = "unknown signal";

	switch (signal) {
	case SIGSEGV:
		return (struct signal_text){segv, sizeof(segv) - 1};
	case SIGABRT:
		return (struct signal_text){abrt, sizeof(abrt) - 1};
	case SIGBUS:
		return (struct signal_text){bus, sizeof(bus) - 1};
	case SIGFPE:
		return (struct signal_text){fpe, sizeof(fpe) - 1};
	case SIGILL:
		return (struct signal_text){ill, sizeof(ill) - 1};
	default:
		return (struct signal_text){unknown, sizeof(unknown) - 1};
	}
}

static void write_notice(int fd, int signal) {
	struct signal_text text = signal_text(signal);
	write_all(fd, crash_prefix, sizeof(crash_prefix) - 1);
	write_all(fd, text.data, text.length);
	write_all(fd, crash_suffix, sizeof(crash_suffix) - 1);
}

static void handle_fatal(int signal, siginfo_t *info, void *context) {
	(void)info;
	(void)context;
	if (handling_fatal) {
		_exit(128 + signal);
	}
	handling_fatal = 1;

	write_notice(STDERR_FILENO, signal);
	int log_fd = (int)crash_log_fd;
	if (log_fd >= 0 && log_fd != STDERR_FILENO) {
		write_notice(log_fd, signal);
	}

	// SA_RESETHAND restored the default action before this handoff
	(void)kill(getpid(), signal);
	_exit(128 + signal);
}

void sweets_crash_handler_set_log_fd(int fd) {
	crash_log_fd = fd >= 0 && fd <= SIG_ATOMIC_MAX ? (sig_atomic_t)fd : -1;
}

void sweets_crash_handler_init(void) {
	stack_t stack = {
		.ss_sp = crash_stack.bytes,
		.ss_size = sizeof(crash_stack.bytes),
	};
	bool stack_ready = sigaltstack(&stack, NULL) == 0;
	if (!stack_ready) {
		static const char warning[] =
			"sweets: failed to install alternate crash stack\n";
		write_all(STDERR_FILENO, warning, sizeof(warning) - 1);
	}

	struct sigaction action = {0};
	action.sa_sigaction = handle_fatal;
	action.sa_flags = SA_SIGINFO | SA_RESETHAND | SA_NODEFER;
	if (stack_ready) {
		action.sa_flags |= SA_ONSTACK;
	}
	sigemptyset(&action.sa_mask);

	const int signals[] = {SIGSEGV, SIGABRT, SIGBUS, SIGFPE, SIGILL};
	for (size_t i = 0; i < sizeof(signals) / sizeof(signals[0]); i++) {
		if (sigaction(signals[i], &action, NULL) < 0) {
			static const char warning[] =
				"sweets: failed to install a fatal signal "
				"handler\n";
			write_all(STDERR_FILENO, warning, sizeof(warning) - 1);
		}
	}
}

#else

void sweets_crash_handler_set_log_fd(int fd) {
	(void)fd;
}

void sweets_crash_handler_init(void) {
}

#endif
