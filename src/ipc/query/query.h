#ifndef SWEETS_IPC_QUERY_H
#define SWEETS_IPC_QUERY_H

#include <stdio.h>

struct sweets_compositor;

// Read-only state projection for IPC queries; each writes an OK/ERR reply
void sweets_ipc_query_outputs(struct sweets_compositor *compositor, FILE *out);
void sweets_ipc_query_output(
	struct sweets_compositor *compositor, const char *name, FILE *out);
void sweets_ipc_query_workspaces(
	struct sweets_compositor *compositor, FILE *out);
void sweets_ipc_query_views(struct sweets_compositor *compositor, FILE *out);
void sweets_ipc_query_config(struct sweets_compositor *compositor, FILE *out);
void sweets_ipc_query_config_sources(
	struct sweets_compositor *compositor, FILE *out);
void sweets_ipc_query_config_error(
	struct sweets_compositor *compositor, FILE *out);
void sweets_ipc_query_inputs(struct sweets_compositor *compositor, FILE *out);
void sweets_ipc_query_input(
	struct sweets_compositor *compositor, const char *match, FILE *out);

#endif
