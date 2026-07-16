#include "util/json.h"

void sweets_json_write_string(FILE *out, const char *s) {
	fputc('"', out);
	if (s != NULL) {
		for (const unsigned char *c = (const unsigned char *)s;
			*c != '\0'; c++) {
			switch (*c) {
			case '"':
				fputs("\\\"", out);
				break;
			case '\\':
				fputs("\\\\", out);
				break;
			case '\n':
				fputs("\\n", out);
				break;
			case '\r':
				fputs("\\r", out);
				break;
			case '\t':
				fputs("\\t", out);
				break;
			case '\b':
				fputs("\\b", out);
				break;
			case '\f':
				fputs("\\f", out);
				break;
			default:
				// Escape remaining control chars; pass UTF-8
				// through
				if (*c < 0x20) {
					fprintf(out, "\\u%04x", *c);
				} else {
					fputc(*c, out);
				}
			}
		}
	}
	fputc('"', out);
}

const char *sweets_json_bool(bool value) {
	return value ? "true" : "false";
}
