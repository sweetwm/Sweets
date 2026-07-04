#ifndef SWEETS_CONFIG_RELOAD_H
#define SWEETS_CONFIG_RELOAD_H

#include <stdbool.h>

struct sweets_compositor;

bool sweets_config_reload(struct sweets_compositor *compositor);

bool sweets_config_watch_start(struct sweets_compositor *compositor);

void sweets_config_watch_stop(struct sweets_compositor *compositor);

void sweets_config_watch_note_reload(struct sweets_compositor *compositor);

#endif
