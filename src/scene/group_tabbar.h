#ifndef SWEETS_SCENE_GROUP_TABBAR_H
#define SWEETS_SCENE_GROUP_TABBAR_H

struct sweets_view;
struct sweets_workspace;

// Redraw every tabbed group's strip on a workspace (into a workspace-owned
// tree)
void sweets_group_tabbar_update(struct sweets_workspace *workspace);

void sweets_group_tabbar_hide(struct sweets_workspace *workspace);

void sweets_group_tabbar_destroy(struct sweets_workspace *workspace);

// Member under a group tab strip at layout point (lx, ly), or NULL
struct sweets_view *sweets_group_tabbar_view_at(
	struct sweets_workspace *workspace, double lx, double ly);

#endif
