#include <getopt.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <wlr/util/log.h>

#include "compositor.h"
#include "diagnostics/crash.h"
#include "diagnostics/log.h"
#include "diagnostics/timing.h"

static void usage(const char *argv0) {
	fprintf(stderr,
		"Usage: %s [options]\n"
		"\n"
		"  -h         show this help and exit\n"
		"  -V         print version and exit\n"
		"  -d         enable debug logging\n"
		"  -l <path>  write the log to <path> (default: XDG state "
		"dir)\n",
		argv0);
}

int main(int argc, char *argv[]) {
	// Install crash handlers first so early failures dump a backtrace
	sweets_crash_handler_init();

	enum wlr_log_importance log_level = WLR_INFO;
	const char *log_path = NULL;

	int opt;
	while ((opt = getopt(argc, argv, "hVdl:")) != -1) {
		switch (opt) {
		case 'V':
			printf("sweets %s\n", SWEETS_VERSION);
			return EXIT_SUCCESS;
		case 'd':
			log_level = WLR_DEBUG;
			break;
		case 'l':
			log_path = optarg;
			break;
		case 'h':
			usage(argv[0]);
			return EXIT_SUCCESS;
		default:
			usage(argv[0]);
			return EXIT_FAILURE;
		}
	}

	sweets_log_init(log_level, log_path);
	wlr_log(WLR_INFO, "Sweets %s starting", SWEETS_VERSION);

	// A disconnecting IPC client must never take down the compositor
	signal(SIGPIPE, SIG_IGN);

	struct sweets_compositor compositor = {0};
	sweets_timer_start(&compositor.start_time);
	int exit_code = EXIT_FAILURE;

	if (!sweets_compositor_init(&compositor)) {
		goto out;
	}
	if (!sweets_compositor_start(&compositor)) {
		goto out;
	}

	sweets_compositor_run(&compositor);
	exit_code = EXIT_SUCCESS;

out:
	sweets_compositor_finish(&compositor);
	wlr_log(WLR_INFO, "Sweets exited");
	sweets_log_finish();
	return exit_code;
}
