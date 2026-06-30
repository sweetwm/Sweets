#ifndef SWEETS_GAPS_H
#define SWEETS_GAPS_H

#include <stddef.h>

struct sweets_config;

struct sweets_resolved_gaps {
	int inner;
	int outer;
};

struct sweets_resolved_gaps sweets_gaps_resolve(
	const struct sweets_config *config, size_t tiled_count);

#endif
