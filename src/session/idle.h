#ifndef SWEETS_SESSION_IDLE_H
#define SWEETS_SESSION_IDLE_H

struct sweets_compositor;
struct sweets_idle;
struct sweets_seat;

struct sweets_idle *sweets_idle_create(struct sweets_compositor *compositor);

void sweets_idle_destroy(struct sweets_idle *idle);

void sweets_idle_notify_activity(struct sweets_seat *seat);

#endif
