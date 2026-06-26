#ifndef SWEETS_COMPOSITOR_SECURITY_CONTEXT_H
#define SWEETS_COMPOSITOR_SECURITY_CONTEXT_H

#include <stdbool.h>

struct sweets_compositor;

bool sweets_security_context_init(struct sweets_compositor *compositor);

#endif
