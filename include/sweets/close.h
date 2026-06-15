#ifndef SWEETS_CLOSE_H
#define SWEETS_CLOSE_H

struct sweets_server;
struct sweets_view;
struct sweets_workspace;

void sweets_close_snapshot_detach(
	struct sweets_view *view, struct sweets_workspace *workspace);
void sweets_close_snapshots_maybe_finish(
	struct sweets_server *server, struct sweets_workspace *workspace);
bool sweets_close_snapshots_active(
	struct sweets_server *server, struct sweets_workspace *workspace);
void sweets_close_snapshots_destroy_all(struct sweets_server *server);

#endif
