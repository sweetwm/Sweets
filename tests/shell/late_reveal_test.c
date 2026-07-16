#include <assert.h>
#include <stdint.h>

#include "shell/view/transaction_target.h"

int main(void) {
	assert(sweets_txn_serial_reached(42, 42));
	assert(sweets_txn_serial_reached(43, 42));
	assert(!sweets_txn_serial_reached(41, 42));

	assert(sweets_txn_serial_reached(1, UINT32_MAX - 1));
	assert(!sweets_txn_serial_reached(UINT32_MAX - 1, 1));

	assert(sweets_txn_xdg_commit_covers(
		42, 42, 0, 0, 1920, 1080, 1920, 1080, 1920, 1080, true));
	assert(sweets_txn_xdg_commit_covers(
		43, 42, 0, 0, 1918, 1078, 1920, 1080, 1920, 1080, true));
	assert(!sweets_txn_xdg_commit_covers(
		43, 42, 10, 10, 1918, 1078, 1920, 1080, 1920, 1080, true));
	assert(!sweets_txn_xdg_commit_covers(
		41, 42, 0, 0, 1920, 1080, 1920, 1080, 1920, 1080, true));
	assert(sweets_txn_xdg_commit_covers(
		41, 42, 10, 10, 1920, 1080, 1940, 1100, 1920, 1080, false));
	assert(sweets_txn_xdg_commit_covers(
		41, 42, 10, 10, 2560, 1440, 2580, 1460, 2558, 1438, false));
	assert(!sweets_txn_xdg_commit_covers(
		42, 42, 0, 0, 1918, 1078, 1918, 1078, 1920, 1080, true));
	assert(!sweets_txn_xdg_commit_covers(
		41, 42, 0, 0, 1918, 1078, 1920, 1079, 1920, 1080, false));
	return 0;
}
