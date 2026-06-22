#include "capture/screencapture.h"

#include <wlr/types/wlr_ext_image_capture_source_v1.h>
#include <wlr/types/wlr_ext_image_copy_capture_v1.h>
#include <wlr/types/wlr_screencopy_v1.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"

// Protocol versions advertised to clients
#define SWEETS_EXT_IMAGE_COPY_CAPTURE_VERSION 1
#define SWEETS_EXT_OUTPUT_IMAGE_CAPTURE_SOURCE_VERSION 1

bool sweets_screencapture_init(struct sweets_compositor *compositor) {
	// Legacy path: grim, slurp-based tools, wf-recorder, older OBS
	compositor->screencopy_manager =
		wlr_screencopy_manager_v1_create(compositor->wl_display);
	if (compositor->screencopy_manager == NULL) {
		wlr_log(WLR_ERROR, "failed to create screencopy manager");
		return false;
	}

	// Modern path: ext-image-copy-capture
	compositor->ext_image_copy_capture_manager =
		wlr_ext_image_copy_capture_manager_v1_create(
			compositor->wl_display,
			SWEETS_EXT_IMAGE_COPY_CAPTURE_VERSION);
	if (compositor->ext_image_copy_capture_manager == NULL) {
		wlr_log(WLR_ERROR,
			"failed to create ext image copy capture manager");
		return false;
	}

	if (!wlr_ext_output_image_capture_source_manager_v1_create(
		    compositor->wl_display,
		    SWEETS_EXT_OUTPUT_IMAGE_CAPTURE_SOURCE_VERSION)) {
		wlr_log(WLR_ERROR,
			"failed to create ext output image capture source");
		return false;
	}

	return true;
}
