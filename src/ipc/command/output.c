#include "ipc/command/output.h"

#include <limits.h>
#include <math.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#include <wlr/types/wlr_output.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "ipc/query/json.h"
#include "ipc/query/query.h"
#include "output/output.h"

static bool parse_int_tok(const char *tok, int *value) {
	if (tok == NULL) {
		return false;
	}
	char *end = NULL;
	long parsed = strtol(tok, &end, 10);
	if (end == tok || *end != '\0' || parsed < INT_MIN ||
		parsed > INT_MAX) {
		return false;
	}
	*value = (int)parsed;
	return true;
}

static bool parse_double_tok(const char *tok, double *value) {
	if (tok == NULL) {
		return false;
	}
	char *end = NULL;
	double parsed = strtod(tok, &end);
	if (end == tok || *end != '\0') {
		return false;
	}
	*value = parsed;
	return true;
}

static bool parse_bool_tok(const char *tok, bool *value) {
	if (tok == NULL) {
		return false;
	}
	if (strcmp(tok, "true") == 0 || strcmp(tok, "on") == 0) {
		*value = true;
		return true;
	}
	if (strcmp(tok, "false") == 0 || strcmp(tok, "off") == 0) {
		*value = false;
		return true;
	}
	return false;
}

static bool set_output_property(struct sweets_monitor_config *monitor,
	const char *prop, char **save, FILE *out) {
	if (strcmp(prop, "scale") == 0) {
		double scale;
		if (!parse_double_tok(strtok_r(NULL, " \t", save), &scale)) {
			fprintf(out, "ERR scale requires a number\n");
			return false;
		}
		if (!sweets_monitor_config_set_scale(monitor, scale)) {
			fprintf(out, "ERR scale must be between 0.1 and 16\n");
			return false;
		}
		return true;
	}
	if (strcmp(prop, "enabled") == 0) {
		bool enabled;
		if (!parse_bool_tok(strtok_r(NULL, " \t", save), &enabled)) {
			fprintf(out, "ERR enabled must be true, false, on, or "
				     "off\n");
			return false;
		}
		sweets_monitor_config_set_enabled(monitor, enabled);
		return true;
	}
	if (strcmp(prop, "power") == 0) {
		bool enabled;
		if (!parse_bool_tok(strtok_r(NULL, " \t", save), &enabled)) {
			fprintf(out, "ERR power must be on or off\n");
			return false;
		}
		sweets_monitor_config_set_enabled(monitor, enabled);
		return true;
	}
	if (strcmp(prop, "adaptive_sync") == 0) {
		bool enabled;
		if (!parse_bool_tok(strtok_r(NULL, " \t", save), &enabled)) {
			fprintf(out,
				"ERR adaptive_sync must be true, false, on, "
				"or off\n");
			return false;
		}
		sweets_monitor_config_set_adaptive_sync(monitor, enabled);
		return true;
	}
	if (strcmp(prop, "transform") == 0) {
		const char *value = strtok_r(NULL, " \t", save);
		enum wl_output_transform transform;
		if (value == NULL ||
			!sweets_transform_from_name(value, &transform)) {
			fprintf(out,
				"ERR transform must be normal|90|180|270|"
				"flipped|flipped-90|flipped-180|flipped-270\n");
			return false;
		}
		sweets_monitor_config_set_transform(monitor, transform);
		return true;
	}
	if (strcmp(prop, "position") == 0) {
		int x, y;
		if (!parse_int_tok(strtok_r(NULL, " \t", save), &x) ||
			!parse_int_tok(strtok_r(NULL, " \t", save), &y)) {
			fprintf(out, "ERR position requires integer x and y\n");
			return false;
		}
		sweets_monitor_config_set_position(monitor, x, y);
		return true;
	}
	if (strcmp(prop, "mode") == 0) {
		int width, height;
		if (!parse_int_tok(strtok_r(NULL, " \t", save), &width) ||
			!parse_int_tok(strtok_r(NULL, " \t", save), &height)) {
			fprintf(out, "ERR mode requires width and height\n");
			return false;
		}
		int refresh_mhz = 0;
		const char *refresh = strtok_r(NULL, " \t", save);
		if (refresh != NULL) {
			double hz;
			if (!parse_double_tok(refresh, &hz) || hz <= 0.0) {
				fprintf(out, "ERR refresh must be a positive "
					     "number\n");
				return false;
			}
			refresh_mhz = (int)lround(hz * 1000.0);
		}
		if (!sweets_monitor_config_set_mode(
			    monitor, width, height, refresh_mhz)) {
			fprintf(out,
				"ERR invalid mode dimensions or refresh\n");
			return false;
		}
		return true;
	}
	fprintf(out, "ERR unknown output property '%s'\n", prop);
	return false;
}

static struct sweets_output *output_by_name(
	struct sweets_compositor *compositor, const char *name) {
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (strcmp(output->wlr_output->name, name) == 0) {
			return output;
		}
	}
	return NULL;
}

static bool parse_output_power_arg(
	const char *prop, char **save, bool *enabled, FILE *out) {
	if (strcmp(prop, "power") != 0 && strcmp(prop, "enabled") != 0) {
		fprintf(out, "ERR output all supports only power on/off\n");
		return false;
	}
	if (!parse_bool_tok(strtok_r(NULL, " \t", save), enabled)) {
		fprintf(out, "ERR %s must be on or off\n", prop);
		return false;
	}
	return true;
}

static void cmd_output_all(struct sweets_compositor *compositor,
	const char *prop, char **save, FILE *out) {
	bool enabled;
	if (!parse_output_power_arg(prop, save, &enabled, out)) {
		return;
	}

	bool saw_output = false;
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		saw_output = true;
		if (!sweets_output_set_enabled(compositor, output, enabled)) {
			fprintf(out, "ERR %s: commit failed\n",
				output->wlr_output->name);
			return;
		}
	}
	if (!saw_output) {
		fprintf(out, "ERR no connected outputs\n");
		return;
	}
	fprintf(out, "OK\n");
}

void sweets_ipc_cmd_output(struct sweets_compositor *compositor,
	const char *name, char **save, bool json, FILE *out) {
	if (name == NULL) {
		fprintf(out, "ERR output requires a name\n");
		return;
	}
	const char *prop = strtok_r(NULL, " \t", save);
	if (prop == NULL) {
		if (json) {
			sweets_ipc_json_output(compositor, name, out);
		} else {
			sweets_ipc_query_output(compositor, name, out);
		}
		return;
	}
	if (strcmp(name, "all") == 0) {
		cmd_output_all(compositor, prop, save, out);
		return;
	}
	struct sweets_monitor_config *monitor =
		sweets_config_monitor_mut(compositor->config, name);
	if (monitor == NULL) {
		fprintf(out, "ERR out of memory\n");
		return;
	}
	if (!set_output_property(monitor, prop, save, out)) {
		return;
	}
	struct sweets_output *output = output_by_name(compositor, name);
	if (output != NULL && !sweets_output_reconfigure(compositor, output)) {
		fprintf(out,
			"ERR %s: commit failed (unsupported mode/scale?)\n",
			name);
		return;
	}
	fprintf(out, "OK\n");
}
