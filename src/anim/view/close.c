#include "anim/view/close.h"

#include "config/config.h"
#include "diagnostics/timing.h"
#include "scene/snapshot.h"

void sweets_anim_close_begin(
	struct sweets_close_fade *fade, const struct sweets_config *config) {
	*fade = (struct sweets_close_fade){0};
	if (!config->anim_enabled || !config->anim_window_close_enabled ||
		config->anim_window_close_ms <= 0) {
		return;
	}
	fade->active = true;
	fade->duration_ms = config->anim_window_close_ms;
	fade->curve = config->anim_window_close_curve;
	sweets_timer_start(&fade->start);
}

bool sweets_anim_close_tick(
	struct sweets_close_fade *fade, struct wlr_scene_tree *snapshot) {
	if (!fade->active) {
		return false;
	}
	double elapsed = sweets_timer_elapsed_ms(&fade->start);
	double progress = elapsed / fade->duration_ms;
	if (progress >= 1.0) {
		fade->active = false;
		return false;
	}
	double eased = sweets_bezier_eval(&fade->curve, progress);
	float opacity = (float)(1.0 - eased);
	sweets_scene_snapshot_set_opacity(snapshot, opacity);
	return true;
}
