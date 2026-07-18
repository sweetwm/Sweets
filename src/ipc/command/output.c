#include "ipc/command/commands.h"

#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#include <wlr/types/wlr_output.h>

#include "compositor/compositor.h"
#include "config/config.h"
#include "config/monitor_transaction.h"
#include "ipc/query/json.h"
#include "ipc/query/query.h"
#include "output/output.h"
#include "util/util.h"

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
		if (!sweets_parse_finite_double(
			    strtok_r(NULL, " \t", save), &scale)) {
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
		if (!sweets_parse_int(strtok_r(NULL, " \t", save), &x) ||
			!sweets_parse_int(strtok_r(NULL, " \t", save), &y)) {
			fprintf(out, "ERR position requires integer x and y\n");
			return false;
		}
		sweets_monitor_config_set_position(monitor, x, y);
		return true;
	}
	if (strcmp(prop, "mode") == 0) {
		int width, height;
		if (!sweets_parse_int(strtok_r(NULL, " \t", save), &width) ||
			!sweets_parse_int(
				strtok_r(NULL, " \t", save), &height)) {
			fprintf(out, "ERR mode requires width and height\n");
			return false;
		}
		int refresh_mhz = 0;
		const char *refresh = strtok_r(NULL, " \t", save);
		if (refresh != NULL) {
			double hz;
			if (!sweets_parse_finite_double(refresh, &hz) ||
				!sweets_monitor_refresh_from_hz(
					hz, &refresh_mhz)) {
				fprintf(out,
					"ERR refresh must be between 0.001 and "
					"1000 Hz\n");
				return false;
			}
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

	size_t output_count = wl_list_length(&compositor->outputs);
	if (output_count == 0) {
		fprintf(out, "ERR no connected outputs\n");
		return;
	}
	struct output_result {
		const char *name;
		bool committed;
	};
	struct output_result *results = calloc(output_count, sizeof(*results));
	if (results == NULL) {
		fprintf(out, "ERR out of memory\n");
		return;
	}

	size_t index = 0;
	bool all_committed = true;
	bool any_committed = false;
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		results[index].name = output->wlr_output->name;
		results[index].committed = sweets_output_set_enabled_deferred(
			compositor, output, enabled);
		all_committed = all_committed && results[index].committed;
		any_committed = any_committed || results[index].committed;
		index++;
	}
	if (any_committed) {
		sweets_output_config_publish(compositor);
	}
	if (all_committed) {
		fprintf(out, "OK\n");
	} else {
		fprintf(out, any_committed
				     ? "ERR output all partially applied\n"
				     : "ERR output all failed\n");
		for (size_t i = 0; i < output_count; i++) {
			fprintf(out, "%s %s\n", results[i].name,
				results[i].committed ? "OK"
						     : "ERR not applied");
		}
	}
	free(results);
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
	struct sweets_monitor_transaction transaction;
	if (!sweets_monitor_transaction_init(
		    &transaction, compositor->config)) {
		fprintf(out, "ERR out of memory\n");
		return;
	}
	struct sweets_config *staged =
		sweets_monitor_transaction_config(&transaction);
	struct sweets_monitor_config *monitor =
		sweets_config_monitor_mut(staged, name);
	if (monitor == NULL) {
		sweets_monitor_transaction_finish(&transaction);
		fprintf(out, "ERR out of memory\n");
		return;
	}
	if (!set_output_property(monitor, prop, save, out)) {
		sweets_monitor_transaction_finish(&transaction);
		return;
	}
	struct sweets_output *output = sweets_output_by_name(compositor, name);
	if (output != NULL &&
		!sweets_output_monitor_test_and_commit(output, monitor)) {
		sweets_monitor_transaction_finish(&transaction);
		fprintf(out,
			"ERR %s: state rejected; active config unchanged\n",
			name);
		return;
	}
	sweets_monitor_transaction_commit(&transaction);
	if (output != NULL) {
		sweets_output_monitor_publish(compositor, output);
	}
	fprintf(out, "OK\n");
}
