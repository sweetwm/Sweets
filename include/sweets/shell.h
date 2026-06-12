#ifndef SWEETS_SHELL_H
#define SWEETS_SHELL_H

#include <stdbool.h>

struct sweets_server;

// Create the xdg-shell global and start listening for toplevels and popups.
bool sweets_xdg_shell_init(struct sweets_server *server);

// Stop listening for new xdg-shell surfaces.
void sweets_xdg_shell_finish(struct sweets_server *server);

#endif
