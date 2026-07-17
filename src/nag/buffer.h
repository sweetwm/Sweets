#ifndef SWEETS_NAG_BUFFER_H
#define SWEETS_NAG_BUFFER_H

struct sweets_nag;
struct sweets_nag_buffer;
struct sweets_nag_buffer_geometry;
struct wl_buffer;

struct sweets_nag_buffer *sweets_nag_buffer_create(struct sweets_nag *nag,
	const struct sweets_nag_buffer_geometry *geometry);
void *sweets_nag_buffer_data(struct sweets_nag_buffer *buffer);
struct wl_buffer *sweets_nag_buffer_wl(struct sweets_nag_buffer *buffer);
void sweets_nag_buffer_discard(struct sweets_nag_buffer *buffer);
void sweets_nag_buffers_finish(struct sweets_nag *nag);

#endif
