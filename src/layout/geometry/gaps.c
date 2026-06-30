#include "layout/geometry/gaps.h"
#include "config/config.h"

struct sweets_resolved_gaps sweets_gaps_resolve(
	const struct sweets_config *config, size_t tiled_count) {
	return (struct sweets_resolved_gaps){
		.inner = config->gap_inner,
		.outer = config->smart_gaps && tiled_count == 1
				 ? 0
				 : config->gap_outer,
	};
}
