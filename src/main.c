#include <getopt.h>
#include <stdio.h>
#include <stdlib.h>
#include <wlr/util/log.h>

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

	// First run
	wlr_log(WLR_INFO, "Sweets exiting: no server wired up yet");
	return EXIT_SUCCESS;
}
