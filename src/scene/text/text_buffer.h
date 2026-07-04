#ifndef SWEETS_SCENE_TEXT_TEXT_BUFFER_H
#define SWEETS_SCENE_TEXT_TEXT_BUFFER_H

struct wlr_scene_tree;
struct wlr_scene_buffer;

struct wlr_scene_buffer *sweets_text_buffer_create(
	struct wlr_scene_tree *parent, const char *text, const char *font,
	int box_width, int box_height, int pad_x, double scale,
	const float color[4]);

#endif
