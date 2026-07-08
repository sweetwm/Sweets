#ifndef SWEETS_SCENE_TABBAR_H
#define SWEETS_SCENE_TABBAR_H

struct sweets_view;
struct sweets_workspace;

void sweets_tabbar_update(struct sweets_workspace *workspace);

void sweets_tabbar_settle(struct sweets_workspace *workspace);

void sweets_tabbar_hide(struct sweets_workspace *workspace);

void sweets_tabbar_destroy(struct sweets_workspace *workspace);

struct sweets_view *sweets_tabbar_view_at(
	struct sweets_workspace *workspace, double lx, double ly);

#endif
