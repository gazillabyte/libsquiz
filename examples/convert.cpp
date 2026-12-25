// Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT
// Print a complete report for a raw cartridge memory file, or for the cartridge
// in a tape drive.
#include <squiz/rust_ffi.h>

#include <cstdint>
#include <exception>
#include <fstream>
#include <iostream>
#include <iterator>
#include <memory>
#include <stdexcept>
#include <string>
#include <vector>

std::string create_report(const std::vector<std::uint8_t>& image, const std::string& scanner, std::int32_t transport) {
    squiz_rust_report_options_v1 options{};
    options.scanner = scanner.c_str();
    options.schema_version = "1.0";
    options.transport = transport;
    options.read_status = SQUIZ_READ_COMPLETE;
    options.cm_updated = SQUIZ_FALSE;
    options.leader_loaded = transport == SQUIZ_TRANSPORT_RFID ? SQUIZ_INAPPLICABLE : SQUIZ_UNKNOWN;

    char* text = nullptr;
    std::uint8_t error[256]{};
    const auto status = squiz_rust_create_report_v1(image.data(), image.size(), &options, &text, error, sizeof(error));
    // Rust allocated the text, so Rust must release it.
    const std::unique_ptr<char, decltype(&squiz_rust_free_string_v1)> owner(text, squiz_rust_free_string_v1);
    if (status != 0) throw std::runtime_error(reinterpret_cast<const char*>(error));
    return text;
}

std::string read_drive(const char* path) {
    std::vector<std::uint8_t> image(SQUIZ_MAX_CM_SIZE);
    std::size_t length = 0;
    char scanner[64]{};
    std::uint8_t error[256]{};
    if (squiz_rust_read_cm_from_path_v1(path, image.data(), image.size(), &length, scanner, sizeof(scanner), error, sizeof(error)) != 0)
        throw std::runtime_error(reinterpret_cast<const char*>(error));
    image.resize(length);
    return create_report(image, scanner, SQUIZ_TRANSPORT_SCSI);
}

std::string read_file(const char* path) {
    std::ifstream file(path, std::ios::binary);
    if (!file) throw std::runtime_error("Cannot open the file");
    const std::vector<std::uint8_t> image(std::istreambuf_iterator<char>(file), {});
    return create_report(image, "Example", SQUIZ_TRANSPORT_RFID);
}

int main(int argc, char** argv) {
    const bool drive = argc == 3 && std::string(argv[1]) == "--drive";
    if (argc != 2 && !drive) {
        std::cerr << "Usage: convert FILE\n       convert --drive DEVICE\n";
        return 2;
    }
    try {
        std::cout << (drive ? read_drive(argv[2]) : read_file(argv[1]));
        return 0;
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
