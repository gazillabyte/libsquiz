/* Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT */
/* Print a complete report for a raw cartridge memory file. */
#include <squiz/rust_ffi.h>
#include <stdio.h>

int main(int argc, char **argv)
{
    static uint8_t image[32768]; /* Larger than any supported chip. */
    uint8_t error[256] = {0};
    squiz_rust_report_options_v1 options = {0};
    char *report = NULL;
    size_t length;
    FILE *file;

    if (argc != 2 || (file = fopen(argv[1], "rb")) == NULL) {
        fprintf(stderr, "Usage: convert FILE\n");
        return 2;
    }
    length = fread(image, 1, sizeof(image), file);
    fclose(file);

    options.scanner = "Example";
    options.schema_version = "1.0";
    options.transport = SQUIZ_TRANSPORT_RFID;
    options.read_status = SQUIZ_READ_COMPLETE;
    options.cm_updated = SQUIZ_FALSE;
    options.leader_loaded = SQUIZ_INAPPLICABLE;
    if (squiz_rust_create_report_v1(image, length, &options, &report, error, sizeof(error)) != 0) {
        fprintf(stderr, "%s\n", (const char *)error);
        return 1;
    }
    fputs(report, stdout);
    squiz_rust_free_string_v1(report);
    return 0;
}
