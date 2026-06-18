#ifndef SWEETS_EXT_WORKSPACE_H
#define SWEETS_EXT_WORKSPACE_H

#include <stdbool.h>

struct sweets_compositor;
struct sweets_output;
struct sweets_workspace;

bool sweets_ext_workspace_init(struct sweets_compositor *compositor);
void sweets_ext_workspace_finish(struct sweets_compositor *compositor);

bool sweets_ext_workspace_output_create(struct sweets_output *output);
void sweets_ext_workspace_output_destroy(struct sweets_output *output);

void sweets_ext_workspace_update(struct sweets_workspace *workspace);
void sweets_ext_workspace_update_output(struct sweets_output *output);

#endif
