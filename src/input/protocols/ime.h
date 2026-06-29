#ifndef SWEETS_IME_H
#define SWEETS_IME_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_keyboard;
struct sweets_seat;
struct wlr_keyboard_key_event;
struct wlr_surface;

bool sweets_ime_init(struct sweets_compositor *compositor);
void sweets_ime_finish(struct sweets_compositor *compositor);

void sweets_ime_set_focus(
	struct sweets_seat *seat, struct wlr_surface *surface);

bool sweets_ime_forward_key(
	struct sweets_keyboard *keyboard, struct wlr_keyboard_key_event *event);
bool sweets_ime_forward_modifiers(struct sweets_keyboard *keyboard);

#endif
