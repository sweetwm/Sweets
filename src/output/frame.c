#include "output/frame.h"

#include <time.h>
#include <wayland-server-core.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/util/log.h>

#include "anim/output_mask.h"
#include "anim/view/move.h"
#include "anim/view/open.h"
#include "anim/workspace/slide.h"
#include "compositor/compositor.h"
#include "diagnostics/log.h"
#include "diagnostics/output_commit.h"
#include "diagnostics/timing.h"
#include "diagnostics/trace.h"
#include "layout/layout.h"
#include "output/output.h"
#include "output/tearing.h"
#include "shell/view/close.h"
#include "shell/view/transaction_pacing.h"

static void log_commit_report(struct sweets_output *output,
	const struct sweets_output_commit_report *report) {
	double duration_ms = (double)report->duration_us / 1000.0;
	if (report->recovered) {
		sweets_log_warn(
			"output %s scene commit recovered after %llu failures "
			"across %llu frames in %.3f ms",
			output->wlr_output->name,
			(unsigned long long)report->failure_count,
			(unsigned long long)report->frame_count, duration_ms);
		return;
	}

	sweets_log_warn("output %s scene commits: %llu failures across %llu "
			"frames in %.3f ms",
		output->wlr_output->name,
		(unsigned long long)report->failure_count,
		(unsigned long long)report->frame_count, duration_ms);
}

static bool commit_output_frame(struct sweets_output *output) {
	struct wlr_scene_output *scene_output = output->scene_output;
	if (sweets_output_wants_tearing(output)) {
		struct wlr_output_state state;
		wlr_output_state_init(&state);
		if (wlr_scene_output_build_state(scene_output, &state, NULL)) {
			state.tearing_page_flip = true;
			if (!wlr_output_test_state(
				    output->wlr_output, &state)) {
				state.tearing_page_flip = false;
			}
			bool committed = wlr_output_commit_state(
				output->wlr_output, &state);
			wlr_output_state_finish(&state);
			return committed;
		}
		wlr_output_state_finish(&state);
	}
	return wlr_scene_output_commit(scene_output, NULL);
}

void sweets_output_handle_frame(struct wl_listener *listener, void *data) {
	struct sweets_output *output = wl_container_of(listener, output, frame);
	struct wlr_scene_output *scene_output = output->scene_output;

	// Advance animations and keep their frames vsync-paced
	if (sweets_ws_slide_tick(output)) {
		wlr_output_schedule_frame(output->wlr_output);
	}
	if (sweets_anim_move_tick(output)) {
		wlr_output_schedule_frame(output->wlr_output);
	}
	if (sweets_close_snapshots_tick(output)) {
		wlr_output_schedule_frame(output->wlr_output);
	}
	if (sweets_anim_open_tick(output)) {
		wlr_output_schedule_frame(output->wlr_output);
	}
	sweets_layout_transition_poll(
		output->compositor, sweets_output_active_workspace(output));

	struct timespec now;
	sweets_anim_output_mask_begin(output);
	bool committed = commit_output_frame(output);
	sweets_anim_output_mask_end(output);
	clock_gettime(CLOCK_MONOTONIC, &now);
	struct sweets_output_commit_report report;
	if (sweets_output_commit_record(
		    &output->commit_diagnostics, committed, &now, &report)) {
		log_commit_report(output, &report);
	}
	wlr_scene_output_send_frame_done(scene_output, &now);
	if (sweets_txn_pace_output(output)) {
		wlr_output_schedule_frame(output->wlr_output);
	}
	sweets_trace_reveal("output=%s frame-done", output->wlr_output->name);

	if (!output->compositor->first_frame_logged) {
		output->compositor->first_frame_logged = true;
		wlr_log(WLR_INFO, "first frame in %.1f ms",
			sweets_timer_elapsed_ms(
				&output->compositor->start_time));
	}
}
