#ifndef SWEETS_CRASH_H
#define SWEETS_CRASH_H

// Install handlers for fatal signals (SIGSEGV/SIGABRT/SIGBUS/SIGFPE/SIGILL)
// that print a backtrace to stderr, then re-raise the signal so the default
// action (core dump / correct exit status) still happens. Call once, as early
// as possible in main, so even startup crashes are captured
void sweets_crash_handler_init(void);

#endif
