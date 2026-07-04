#ifndef SWEETS_POPUP_H
#define SWEETS_POPUP_H

struct sweets_compositor;
struct wlr_xdg_popup;
struct wlr_scene_tree;
struct wlr_output;

void sweets_popup_create(struct sweets_compositor *compositor,
	struct wlr_xdg_popup *xdg_popup, struct wlr_scene_tree *parent_tree,
	struct wlr_output *output);

void sweets_layer_popup_create(struct sweets_compositor *compositor,
	struct wlr_xdg_popup *xdg_popup, struct wlr_scene_tree *owner_tree,
	struct wlr_output *output);

#endif
