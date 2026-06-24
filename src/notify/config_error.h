#ifndef SWEETS_NOTIFY_CONFIG_ERROR_H
#define SWEETS_NOTIFY_CONFIG_ERROR_H

struct sweets_compositor;

// Reconcile the on-screen error bar
void sweets_config_error_notify(struct sweets_compositor *compositor);

// Hide the bar without touching the recorded error (manual keybind dismiss)
void sweets_config_error_notify_dismiss(struct sweets_compositor *compositor);

// Tear down any running bar on shutdown
void sweets_config_error_notify_finish(struct sweets_compositor *compositor);

#endif
