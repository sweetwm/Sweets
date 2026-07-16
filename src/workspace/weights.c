#include "output/output.h"
#include "workspace/workspace.h"

double sweets_workspace_master_percent(
	const struct sweets_workspace *workspace) {
	if (workspace == NULL) {
		return 0.0;
	}
	if (workspace->special) {
		return workspace->master_percent;
	}
	return workspace->output != NULL ? workspace->output->master_percent
					 : 0.0;
}

void sweets_workspace_set_master_percent(
	struct sweets_workspace *workspace, double percent) {
	if (workspace == NULL) {
		return;
	}
	if (workspace->special) {
		workspace->master_percent = percent;
	} else if (workspace->output != NULL) {
		workspace->output->master_percent = percent;
	}
}

static double *dwindle_ratio_store(struct sweets_workspace *workspace) {
	if (workspace->special) {
		return workspace->dwindle_ratio;
	}
	return workspace->output != NULL ? workspace->output->dwindle_ratio
					 : NULL;
}

double sweets_workspace_dwindle_ratio(
	const struct sweets_workspace *workspace, int split) {
	if (workspace == NULL) {
		return 50.0;
	}
	// Split 0 is the master column, shared with tile
	if (split <= 0) {
		return sweets_workspace_master_percent(workspace);
	}
	if (split >= SWEETS_DWINDLE_MAX_SPLITS) {
		return 50.0;
	}
	const double *store =
		dwindle_ratio_store((struct sweets_workspace *)workspace);
	return store != NULL ? store[split] : 50.0;
}

void sweets_workspace_set_dwindle_ratio(
	struct sweets_workspace *workspace, int split, double percent) {
	if (workspace == NULL) {
		return;
	}
	if (split <= 0) {
		sweets_workspace_set_master_percent(workspace, percent);
		return;
	}
	if (split >= SWEETS_DWINDLE_MAX_SPLITS) {
		return;
	}
	double *store = dwindle_ratio_store(workspace);
	if (store != NULL) {
		store[split] = percent;
	}
}

static double *grid_row_weight_store(struct sweets_workspace *workspace) {
	if (workspace->special) {
		return workspace->grid_row_weight;
	}
	return workspace->output != NULL ? workspace->output->grid_row_weight
					 : NULL;
}

double sweets_workspace_grid_row_weight(
	const struct sweets_workspace *workspace, int row) {
	if (workspace == NULL || row < 0 || row >= SWEETS_GRID_MAX_ROWS) {
		return 1.0;
	}
	const double *store =
		grid_row_weight_store((struct sweets_workspace *)workspace);
	return store != NULL ? store[row] : 1.0;
}

void sweets_workspace_set_grid_row_weight(
	struct sweets_workspace *workspace, int row, double weight) {
	if (workspace == NULL || row < 0 || row >= SWEETS_GRID_MAX_ROWS) {
		return;
	}
	double *store = grid_row_weight_store(workspace);
	if (store != NULL) {
		store[row] = weight;
	}
}
