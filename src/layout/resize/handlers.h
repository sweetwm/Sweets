#ifndef SWEETS_LAYOUT_RESIZE_HANDLERS_H
#define SWEETS_LAYOUT_RESIZE_HANDLERS_H

#include <stdbool.h>
#include <stdint.h>

struct sweets_compositor;
struct sweets_view;

// --- focused resize ---

bool sweets_layout_resize_focused(
	struct sweets_compositor *compositor, bool vertical, bool grow);

// --- tile ---

double sweets_layout_master_percent(struct sweets_view *view);

void sweets_layout_resize_split(struct sweets_view *view, uint32_t edges,
	double start_percent, int dx, int dy);

struct sweets_view *sweets_layout_stack_neighbor(
	struct sweets_view *view, uint32_t edges);

void sweets_layout_resize_stack(struct sweets_view *view, uint32_t edges,
	double start_self, double start_other, int dx, int dy);

// --- centered master ---

void sweets_layout_resize_centered(struct sweets_view *view, uint32_t edges,
	double start_percent, int dx, int dy);

struct sweets_view *sweets_layout_centered_stack_neighbor(
	struct sweets_view *view, uint32_t edges);

void sweets_layout_resize_centered_stack(struct sweets_view *view,
	uint32_t edges, double start_self, double start_other, int dx, int dy);

// --- columns ---

struct sweets_view *sweets_layout_columns_neighbor(
	struct sweets_view *view, uint32_t edges);

void sweets_layout_resize_columns(struct sweets_view *view, uint32_t edges,
	double start_self, double start_other, int dx, int dy);

bool sweets_layout_resize_columns_keyboard(
	struct sweets_view *view, bool vertical, bool grow);

// --- dwindle ---

bool sweets_layout_dwindle_drag_start(struct sweets_view *view, uint32_t edges,
	double *vertical_ratio, double *horizontal_ratio);

void sweets_layout_resize_dwindle(struct sweets_view *view, uint32_t edges,
	double start_vertical, double start_horizontal, int dx, int dy);

// --- grid ---

bool sweets_layout_grid_drag_start(struct sweets_view *view, uint32_t edges,
	double *col_self, double *col_other, double *row_self,
	double *row_other);

void sweets_layout_resize_grid(struct sweets_view *view, uint32_t edges,
	double start_col_self, double start_col_other, double start_row_self,
	double start_row_other, int dx, int dy);

bool sweets_layout_resize_grid_keyboard(
	struct sweets_view *view, bool vertical, bool grow);

#endif
