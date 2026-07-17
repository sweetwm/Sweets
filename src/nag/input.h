#ifndef SWEETS_NAG_INPUT_H
#define SWEETS_NAG_INPUT_H

enum sweets_nag_input_result {
	SWEETS_NAG_INPUT_OK,
	SWEETS_NAG_INPUT_EMPTY,
	SWEETS_NAG_INPUT_TOO_LARGE,
	SWEETS_NAG_INPUT_INVALID,
	SWEETS_NAG_INPUT_ERROR,
};

enum sweets_nag_input_result sweets_nag_read_message(int fd, char **message);

#endif
