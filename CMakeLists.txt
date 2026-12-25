# Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT
# Build the Rust static library with Cargo and offer it as squiz::rust.
cmake_minimum_required(VERSION 3.24)
project(libsquiz_rust LANGUAGES C CXX)

find_program(CARGO_EXECUTABLE cargo REQUIRED)
set(cargo_dir "${CMAKE_CURRENT_BINARY_DIR}/cargo")
if(MSVC)
  if(NOT CMAKE_CXX_COMPILER_ARCHITECTURE_ID STREQUAL "x64")
    message(FATAL_ERROR "libsquiz supports MSVC x64 only")
  endif()
  set(cargo_target --target x86_64-pc-windows-msvc)
  set(library "${cargo_dir}/x86_64-pc-windows-msvc/release/squiz_rust.lib")
  # Rust must use the same C runtime as the program: static (/MT) or DLL (/MD).
  # A release build of Rust never uses the debug runtime.
  if(CMAKE_MSVC_RUNTIME_LIBRARY AND NOT CMAKE_MSVC_RUNTIME_LIBRARY MATCHES "DLL")
    set(crt_static "+crt-static")
  else()
    set(crt_static "-crt-static")
  endif()
  set(cargo_environment "${CMAKE_COMMAND}" -E env "RUSTFLAGS=-Ctarget-feature=${crt_static}")
elseif(UNIX AND NOT CMAKE_CROSSCOMPILING)
  set(library "${cargo_dir}/release/libsquiz_rust.a")
else()
  message(FATAL_ERROR "libsquiz supports MSVC x64 and native Unix builds")
endif()

# Cargo itself decides whether anything needs building.
add_custom_target(squiz_rust_build
  COMMAND ${cargo_environment} "${CARGO_EXECUTABLE}" build --release --locked --lib
    --manifest-path "${CMAKE_CURRENT_SOURCE_DIR}/Cargo.toml" --target-dir "${cargo_dir}" ${cargo_target}
  BYPRODUCTS "${library}"
  VERBATIM)

add_library(squiz_rust INTERFACE)
add_library(squiz::rust ALIAS squiz_rust)
add_dependencies(squiz_rust squiz_rust_build)
target_include_directories(squiz_rust INTERFACE "${CMAKE_CURRENT_SOURCE_DIR}/include")
target_link_libraries(squiz_rust INTERFACE "${library}")
# System libraries that Rust's standard library needs.
if(WIN32)
  target_link_libraries(squiz_rust INTERFACE kernel32 ntdll userenv ws2_32 dbghelp synchronization)
else()
  find_package(Threads REQUIRED)
  target_link_libraries(squiz_rust INTERFACE Threads::Threads ${CMAKE_DL_LIBS} m)
endif()

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  add_executable(convert examples/convert.cpp)
  target_compile_features(convert PRIVATE cxx_std_17)
  target_link_libraries(convert PRIVATE squiz::rust)
  add_test(NAME convert COMMAND convert "${CMAKE_CURRENT_SOURCE_DIR}/tests/data/synthetic-01.cm")
  set_tests_properties(convert PROPERTIES PASS_REGULAR_EXPRESSION "\"chipid\": \"[0-9A-F]+\"")
endif()
