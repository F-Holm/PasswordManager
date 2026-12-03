cmake_minimum_required(VERSION 3.28.3)
project(PasswordManager VERSION 1.0.0 LANGUAGES C CXX)

option(ENABLE_COVERAGE "Enable Coverage" OFF)
option(ENABLE_LINT "Enable Lint" OFF)
option(ENABLE_ASAN "Enable AddressSanitizer (ASan)" OFF)
option(ENABLE_LSAN "Enable LeakSanitizer (LSan)" OFF)
option(ENABLE_UBSAN "Enable UndefinedBehaviorSanitizer (UBSan)" OFF)
option(ENABLE_TSAN "Enable ThreadSanitizer (TSan)" OFF)
option(ENABLE_CCACHE "Enable ccache" ON)

list(APPEND CMAKE_MODULE_PATH "${CMAKE_SOURCE_DIR}/cmake")

# Every static module ends up inside the shared core library as well.
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
include(GNUInstallDirs)

include(NoInSourceBuilds)
include(Ccache)
include(ClangTidy)
include(Config)
include(Coverage)
include(CppCheck)
include(CTest)
include(Instrumentation)
include(Rust)
include(SQLite)
include(Testing)

add_subdirectory(src)
add_subdirectory(tests)

# Archives of what `cmake --install` puts in place, written to package/.
set(CPACK_PACKAGE_NAME "PasswordManagerCore")
set(CPACK_PACKAGE_VENDOR "Password Manager")
set(CPACK_PACKAGE_DESCRIPTION_SUMMARY "Password Manager core library (C interface)")
set(CPACK_PACKAGE_DIRECTORY "${PROJECT_SOURCE_DIR}/package")
if (WIN32)
    set(CPACK_GENERATOR "ZIP")
else()
    set(CPACK_GENERATOR "TGZ")
endif()
include(CPack)
