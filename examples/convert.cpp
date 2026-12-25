// Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT
// Print a complete report for a raw cartridge memory file.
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

std::string create_report(const std::vector<std::uint8_t>& image, const std::string& scanner) {
    squiz_rust_report_options_v1 options{};
    options.scanner = scanner.c_str();
    options.schema_version = "1.0";
    options.transport = SQUIZ_TRANSPORT_RFID;
    options.read_status = SQUIZ_READ_COMPLETE;
    options.cm_updated = SQUIZ_FALSE;
    options.leader_loaded = SQUIZ_INAPPLICABLE;

    char* text = nullptr;
    std::uint8_t error[256]{};
    const auto status = squiz_rust_create_report_v1(image.data(), image.size(), &options, &text, error, sizeof(error));
    // Rust allocated the text, so Rust must release it.
    const std::unique_ptr<char, decltype(&squiz_rust_free_string_v1)> owner(text, squiz_rust_free_string_v1);
    if (status != 0) throw std::runtime_error(reinterpret_cast<const char*>(error));
    return text;
}

int main(int argc, char** argv) {
    if (argc != 2) {
        std::cerr << "Usage: convert FILE\n";
        return 2;
    }
    try {
        std::ifstream file(argv[1], std::ios::binary);
        if (!file) throw std::runtime_error("Cannot open the file");
        const std::vector<std::uint8_t> image(std::istreambuf_iterator<char>(file), {});
        std::cout << create_report(image, "Example");
        return 0;
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
