#include "shell/xdg/protocols.h"

#include <wlr/types/wlr_xdg_foreign_registry.h>
#include <wlr/types/wlr_xdg_foreign_v1.h>
#include <wlr/types/wlr_xdg_foreign_v2.h>
#include <wlr/util/log.h>

#include "compositor/compositor.h"

bool sweets_xdg_foreign_init(struct sweets_compositor *compositor) {
	compositor->xdg_foreign_registry =
		wlr_xdg_foreign_registry_create(compositor->wl_display);
	if (compositor->xdg_foreign_registry == NULL) {
		wlr_log(WLR_ERROR, "failed to create xdg-foreign registry");
		return false;
	}

	compositor->xdg_foreign_v1 = wlr_xdg_foreign_v1_create(
		compositor->wl_display, compositor->xdg_foreign_registry);
	if (compositor->xdg_foreign_v1 == NULL) {
		wlr_log(WLR_ERROR, "failed to create xdg-foreign v1");
		return false;
	}

	compositor->xdg_foreign_v2 = wlr_xdg_foreign_v2_create(
		compositor->wl_display, compositor->xdg_foreign_registry);
	if (compositor->xdg_foreign_v2 == NULL) {
		wlr_log(WLR_ERROR, "failed to create xdg-foreign v2");
		return false;
	}

	return true;
}

void sweets_xdg_foreign_finish(struct sweets_compositor *compositor) {
	compositor->xdg_foreign_v2 = NULL;
	compositor->xdg_foreign_v1 = NULL;
	compositor->xdg_foreign_registry = NULL;
}
