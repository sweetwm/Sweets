#ifndef SWEETS_CRASH_H
#define SWEETS_CRASH_H

// Install fatal-signal handlers that dump a backtrace, then re-raise for the
// default action. Call once, as early as possible in main
void sweets_crash_handler_init(void);

#endif
