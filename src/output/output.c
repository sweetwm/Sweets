#include "output/output.h"

#include <string.h>
#include <wlr/types/wlr_output.h>

#include "compositor/compositor.h"
#include "layout/layout.h"
#include "scene/background.h"
#include "session/lock.h"
#include "shell/layer_shell.h"
#include "workspace/special.h"

void sweets_output_refresh_layout(struct sweets_compositor *compositor) {
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		sweets_session_lock_reconfigure_output(compositor, output);
		sweets_layer_arrange(output);
	}
	sweets_background_update(compositor);
	sweets_special_workspace_update(compositor);
	sweets_layout_arrange(compositor);
}

struct sweets_output *sweets_output_from_wlr(
	struct sweets_compositor *compositor, struct wlr_output *wlr_output) {
	if (wlr_output == NULL) {
		return NULL;
	}
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (output->wlr_output == wlr_output) {
			return output;
		}
	}
	return NULL;
}

void sweets_output_schedule_frame(struct sweets_output *output) {
	if (output == NULL || output->wlr_output == NULL) {
		return;
	}
	wlr_output_schedule_frame(output->wlr_output);
}

struct sweets_output *sweets_output_by_name(
	struct sweets_compositor *compositor, const char *name) {
	if (name == NULL) {
		return NULL;
	}
	struct sweets_output *output;
	wl_list_for_each (output, &compositor->outputs, link) {
		if (strcmp(output->wlr_output->name, name) == 0) {
			return output;
		}
	}
	return NULL;
}
