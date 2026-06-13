#include <getopt.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <wlr/util/log.h>

#include "sweets/crash.h"
#include "sweets/server.h"

static void usage(const char *argv0) {
	fprintf(stderr,
		"Usage: %s [options]\n"
		"\n"
		"  -h        show this help and exit\n"
		"  -V        print version and exit\n"
		"  -d        enable debug logging\n",
		argv0);
}

int main(int argc, char *argv[]) {
	// Install crash handlers first so even early failures dump a backtrace
	sweets_crash_handler_init();

	enum wlr_log_importance log_level = WLR_INFO;

	int opt;
	while ((opt = getopt(argc, argv, "hVd")) != -1) {
		switch (opt) {
		case 'V':
			printf("sweets %s\n", SWEETS_VERSION);
			return EXIT_SUCCESS;
		case 'd':
			log_level = WLR_DEBUG;
			break;
		case 'h':
			usage(argv[0]);
			return EXIT_SUCCESS;
		default:
			usage(argv[0]);
			return EXIT_FAILURE;
		}
	}

	wlr_log_init(log_level, NULL);
	wlr_log(WLR_INFO, "Sweets %s starting", SWEETS_VERSION);

	// A disconnecting IPC client must never take down the compositor
	signal(SIGPIPE, SIG_IGN);

	struct sweets_server server = {0};
	int exit_code = EXIT_FAILURE;

	if (!sweets_server_init(&server)) {
		goto out;
	}
	if (!sweets_server_start(&server)) {
		goto out;
	}

	sweets_server_run(&server);
	exit_code = EXIT_SUCCESS;

out:
	sweets_server_finish(&server);
	wlr_log(WLR_INFO, "Sweets exited");
	return exit_code;
}
