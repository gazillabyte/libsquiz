/* Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT */
/**
 * @file include/squiz/rust_ffi.h
 * @brief Declare the versioned C ABI for the Rust cartridge report library.
 * @details Every function borrows caller-owned memory only for the duration of
 * the call, and may be called from any thread. No exception, reader handle or
 * Rust type crosses the ABI. The library allocates the JSON text it returns;
 * release it with squiz_rust_free_string_v1, never with free().
 *
 * Functions that return int32_t give 0 for success, 1 if the data is refused,
 * or 2 for invalid arguments or an internal error. Each can describe a failure
 * as NUL-terminated UTF-8, cut to fit, in a buffer that the caller supplies.
 * Pass NULL and 0 to omit that text. It is not written for invalid arguments.
 */
#ifndef SQUIZ_RUST_FFI_H
#define SQUIZ_RUST_FFI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/** Validate a UTF-8 JSON report. Input and error buffers must not overlap. */
int32_t squiz_rust_validate_report_v1(const uint8_t *input, size_t length,
                                    uint8_t *error, size_t error_capacity);

/** Compute the transfer size from raw CM bytes. Returns zero on failure. */
size_t squiz_rust_raw_image_size_v1(const uint8_t *input, size_t length);

/**
 * Convert a complete raw CM image to the JSON fields recorded on the chip.
 * Identical images give identical text. On success *json is NUL-terminated
 * UTF-8, and otherwise NULL.
 */
int32_t squiz_rust_cm_to_json_v1(const uint8_t *input, size_t length, char **json,
                                 uint8_t *error, size_t error_capacity);

enum { SQUIZ_TRANSPORT_UNKNOWN = 0, SQUIZ_TRANSPORT_RFID = 1, SQUIZ_TRANSPORT_SCSI = 2 };
enum { SQUIZ_READ_UNKNOWN = 0, SQUIZ_READ_COMPLETE = 1, SQUIZ_READ_PARTIAL = 2, SQUIZ_READ_FAILED = 3 };
/** TRUE needs a confirmed observation: an uncertain write is UNKNOWN. */
enum { SQUIZ_UNKNOWN = 0, SQUIZ_FALSE = 1, SQUIZ_TRUE = 2, SQUIZ_INAPPLICABLE = 3 };

/** What the caller knows about the scan. Zero-initialize, then fill in. */
typedef struct squiz_rust_report_options_v1 {
    const char *scanner;          /**< Required, UTF-8. */
    const char *schema_version;   /**< Required, such as "1.0". */
    const char *creator;          /**< NULL for "LTO Squiz". */
    const char *software_version; /**< NULL to omit. */
    int32_t transport;            /**< SQUIZ_TRANSPORT_... */
    int32_t read_status;          /**< SQUIZ_READ_... */
    int32_t cm_updated;           /**< SQUIZ_UNKNOWN, _FALSE, _TRUE or _INAPPLICABLE. */
    int32_t leader_loaded;        /**< SQUIZ_UNKNOWN, _FALSE, _TRUE or _INAPPLICABLE. */
    /** After a verified update of the same chip, the earlier report, whose
     *  event UUID and time are kept. NULL and 0 for a new scan. */
    const uint8_t *previous_report;
    size_t previous_report_length;
} squiz_rust_report_options_v1;

/** Create a complete report from a raw CM image. *report is as for *json. */
int32_t squiz_rust_create_report_v1(const uint8_t *input, size_t length,
                                    const squiz_rust_report_options_v1 *options, char **report,
                                    uint8_t *error, size_t error_capacity);

/** Release text returned by this library. NULL is allowed. */
void squiz_rust_free_string_v1(char *text);

#ifdef __cplusplus
}
#endif

#endif
