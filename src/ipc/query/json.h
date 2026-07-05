#ifndef SWEETS_IPC_QUERY_JSON_H
#define SWEETS_IPC_QUERY_JSON_H

#include <stdio.h>

struct sweets_compositor;

// JSON projections of the read-only queries
void sweets_ipc_json_outputs(struct sweets_compositor *compositor, FILE *out);
void sweets_ipc_json_output(
	struct sweets_compositor *compositor, const char *name, FILE *out);
void sweets_ipc_json_workspaces(
	struct sweets_compositor *compositor, FILE *out);
void sweets_ipc_json_views(struct sweets_compositor *compositor, FILE *out);
void sweets_ipc_json_config(struct sweets_compositor *compositor, FILE *out);
void sweets_ipc_json_config_sources(
	struct sweets_compositor *compositor, FILE *out);
void sweets_ipc_json_config_error(
	struct sweets_compositor *compositor, FILE *out);
void sweets_ipc_json_inputs(struct sweets_compositor *compositor, FILE *out);
void sweets_ipc_json_input(
	struct sweets_compositor *compositor, const char *match, FILE *out);

#endif
