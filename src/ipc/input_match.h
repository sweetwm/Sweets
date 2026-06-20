#ifndef SWEETS_IPC_INPUT_MATCH_H
#define SWEETS_IPC_INPUT_MATCH_H

struct sweets_compositor;
struct wlr_input_device;

enum sweets_ipc_input_kind {
	SWEETS_IPC_INPUT_KEYBOARD,
	SWEETS_IPC_INPUT_POINTER,
	SWEETS_IPC_INPUT_TOUCH,
	SWEETS_IPC_INPUT_TABLET,
	SWEETS_IPC_INPUT_TABLET_PAD,
	SWEETS_IPC_INPUT_SWITCH,
};

enum sweets_ipc_input_match_status {
	SWEETS_IPC_INPUT_MATCH_NONE,
	SWEETS_IPC_INPUT_MATCH_ONE,
	SWEETS_IPC_INPUT_MATCH_MULTIPLE,
};

struct sweets_ipc_input_match {
	enum sweets_ipc_input_kind kind;
	struct wlr_input_device *device;
};

const char *sweets_ipc_input_kind_name(enum sweets_ipc_input_kind kind);
enum sweets_ipc_input_match_status sweets_ipc_find_input(
	struct sweets_compositor *compositor, const char *substring,
	struct sweets_ipc_input_match *match);

#endif
