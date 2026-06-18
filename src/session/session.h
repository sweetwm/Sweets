#ifndef SWEETS_SESSION_SESSION_H
#define SWEETS_SESSION_SESSION_H

struct sweets_compositor;

void sweets_session_start(struct sweets_compositor *compositor);
void sweets_session_stop(struct sweets_compositor *compositor);

#endif
