#include <string.h>

#include "nag/nag.h"
#include "wlr-layer-shell-unstable-v1-client-protocol.h"

// Any button press dismisses the bar
static void pointer_button(void *data, struct wl_pointer *pointer,
	uint32_t serial, uint32_t time, uint32_t button, uint32_t state) {
	struct sweets_nag *nag = data;
	if (state == WL_POINTER_BUTTON_STATE_PRESSED) {
		nag->running = false;
	}
}

static void pointer_enter(void *data, struct wl_pointer *pointer,
	uint32_t serial, struct wl_surface *surface, wl_fixed_t sx,
	wl_fixed_t sy) {
}
static void pointer_leave(void *data, struct wl_pointer *pointer,
	uint32_t serial, struct wl_surface *surface) {
}
static void pointer_motion(void *data, struct wl_pointer *pointer,
	uint32_t time, wl_fixed_t sx, wl_fixed_t sy) {
}
static void pointer_axis(void *data, struct wl_pointer *pointer, uint32_t time,
	uint32_t axis, wl_fixed_t value) {
}

static const struct wl_pointer_listener pointer_listener = {
	.enter = pointer_enter,
	.leave = pointer_leave,
	.motion = pointer_motion,
	.button = pointer_button,
	.axis = pointer_axis,
};

static void seat_capabilities(
	void *data, struct wl_seat *seat, uint32_t capabilities) {
	struct sweets_nag *nag = data;
	bool has_pointer = (capabilities & WL_SEAT_CAPABILITY_POINTER) != 0;
	if (has_pointer && nag->pointer == NULL) {
		nag->pointer = wl_seat_get_pointer(seat);
		if (nag->pointer != NULL &&
			wl_pointer_add_listener(
				nag->pointer, &pointer_listener, nag) < 0) {
			wl_pointer_destroy(nag->pointer);
			nag->pointer = NULL;
		}
	} else if (!has_pointer && nag->pointer != NULL) {
		wl_pointer_destroy(nag->pointer);
		nag->pointer = NULL;
	}
}

static void seat_name(void *data, struct wl_seat *seat, const char *name) {
}

static const struct wl_seat_listener seat_listener = {
	.capabilities = seat_capabilities,
	.name = seat_name,
};

static void registry_global(void *data, struct wl_registry *registry,
	uint32_t name, const char *interface, uint32_t version) {
	struct sweets_nag *nag = data;
	if (strcmp(interface, wl_compositor_interface.name) == 0) {
		uint32_t bind = version < 6 ? version : 6;
		nag->compositor = wl_registry_bind(
			registry, name, &wl_compositor_interface, bind);
	} else if (strcmp(interface, wl_shm_interface.name) == 0) {
		nag->shm =
			wl_registry_bind(registry, name, &wl_shm_interface, 1);
	} else if (strcmp(interface, zwlr_layer_shell_v1_interface.name) == 0) {
		uint32_t bind = version < 4 ? version : 4;
		nag->layer_shell = wl_registry_bind(
			registry, name, &zwlr_layer_shell_v1_interface, bind);
	} else if (strcmp(interface, wl_seat_interface.name) == 0) {
		nag->seat =
			wl_registry_bind(registry, name, &wl_seat_interface, 1);
		if (nag->seat != NULL && wl_seat_add_listener(nag->seat,
						 &seat_listener, nag) < 0) {
			wl_seat_destroy(nag->seat);
			nag->seat = NULL;
		}
	} else if (strcmp(interface, wl_output_interface.name) == 0) {
		struct wl_output *output = wl_registry_bind(
			registry, name, &wl_output_interface, 1);
		if (output == NULL) {
			return;
		}
		struct sweets_nag_bar *bar =
			sweets_nag_add_output(nag, output, name);
		if (bar != NULL && nag->ready) {
			sweets_nag_bar_materialize(bar);
		}
	}
}

static void registry_remove(
	void *data, struct wl_registry *registry, uint32_t name) {
	struct sweets_nag *nag = data;
	sweets_nag_remove_output(nag, name);
}

static const struct wl_registry_listener registry_listener = {
	.global = registry_global,
	.global_remove = registry_remove,
};

bool sweets_nag_registry_init(struct sweets_nag *nag) {
	nag->registry = wl_display_get_registry(nag->display);
	if (nag->registry == NULL) {
		return false;
	}
	if (wl_registry_add_listener(nag->registry, &registry_listener, nag) <
		0) {
		wl_registry_destroy(nag->registry);
		nag->registry = NULL;
		return false;
	}
	return true;
}

void sweets_nag_registry_finish(struct sweets_nag *nag) {
	if (nag->pointer != NULL) {
		wl_pointer_destroy(nag->pointer);
		nag->pointer = NULL;
	}
	if (nag->seat != NULL) {
		wl_seat_destroy(nag->seat);
		nag->seat = NULL;
	}
	if (nag->layer_shell != NULL) {
		zwlr_layer_shell_v1_destroy(nag->layer_shell);
		nag->layer_shell = NULL;
	}
	if (nag->shm != NULL) {
		wl_shm_destroy(nag->shm);
		nag->shm = NULL;
	}
	if (nag->compositor != NULL) {
		wl_compositor_destroy(nag->compositor);
		nag->compositor = NULL;
	}
	if (nag->registry != NULL) {
		wl_registry_destroy(nag->registry);
		nag->registry = NULL;
	}
}
