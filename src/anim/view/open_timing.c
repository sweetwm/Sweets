#include "anim/view/open_timing.h"

double sweets_anim_open_effect_progress(double elapsed_ms, double duration_ms) {
	if (duration_ms <= 0.0 || elapsed_ms >= duration_ms) {
		return 1.0;
	}
	if (elapsed_ms <= 0.0) {
		return 0.0;
	}
	return elapsed_ms / duration_ms;
}
