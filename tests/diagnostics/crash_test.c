#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

#include "diagnostics/crash.h"

static int inspect_installation(void) {
	stack_t stack;
	if (sigaltstack(NULL, &stack) < 0 ||
		(stack.ss_flags & SS_DISABLE) != 0 || stack.ss_sp == NULL ||
		stack.ss_size == 0) {
		return 1;
	}

	const int signals[] = {SIGSEGV, SIGABRT, SIGBUS, SIGFPE, SIGILL};
	for (size_t i = 0; i < sizeof(signals) / sizeof(signals[0]); i++) {
		struct sigaction action;
		if (sigaction(signals[i], NULL, &action) < 0 ||
			(action.sa_flags & SA_SIGINFO) == 0 ||
			(action.sa_flags & SA_RESETHAND) == 0 ||
			(action.sa_flags & SA_NODEFER) == 0 ||
			(action.sa_flags & SA_ONSTACK) == 0 ||
			action.sa_sigaction == NULL) {
			return 1;
		}
	}
	return 0;
}

static int trigger_crash(const char *path) {
	int fd = open(path, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0600);
	if (fd < 0) {
		return 1;
	}
	sweets_crash_handler_set_log_fd(fd);
	raise(SIGSEGV);
	close(fd);
	return 1;
}

int main(int argc, char **argv) {
	if (argc < 2) {
		return 2;
	}
	sweets_crash_handler_init();
	if (strcmp(argv[1], "inspect") == 0 && argc == 2) {
		return inspect_installation();
	}
	if (strcmp(argv[1], "crash") == 0 && argc == 3) {
		return trigger_crash(argv[2]);
	}
	fprintf(stderr, "usage: %s inspect | crash LOG_PATH\n", argv[0]);
	return 2;
}
