#ifndef SWEETS_TEST_INTEGRATION_CLIENT_H
#define SWEETS_TEST_INTEGRATION_CLIENT_H

#include <stdbool.h>

struct wl_display;

bool lifecycle_client_dispatch(struct wl_display *display, int timeout_ms);

#endif
