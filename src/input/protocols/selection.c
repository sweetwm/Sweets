#include "input/protocols/selection.h"

#include <wlr/types/wlr_data_control_v1.h>
#include <wlr/types/wlr_ext_data_control_v1.h>
#include <wlr/types/wlr_primary_selection_v1.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"

bool sweets_selection_init(struct sweets_compositor *compositor) {
	compositor->data_control_manager =
		wlr_data_control_manager_v1_create(compositor->wl_display);
	if (compositor->data_control_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create data-control manager");
		return false;
	}

	compositor->ext_data_control_manager =
		wlr_ext_data_control_manager_v1_create(
			compositor->wl_display, 1);
	if (compositor->ext_data_control_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create ext-data-control manager");
		return false;
	}

	compositor->primary_selection_manager =
		wlr_primary_selection_v1_device_manager_create(
			compositor->wl_display);
	if (compositor->primary_selection_manager == NULL) {
		wlr_log(WLR_ERROR,
			"failed to create primary-selection manager");
		return false;
	}

	return true;
}
