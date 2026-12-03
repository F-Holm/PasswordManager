set(CORE_SOURCES
    src/core.cc
    src/core_interface.cc
    src/password_generator.cc
    src/process_hardening.cc
    src/vault_export.cc
)

add_library(core STATIC ${CORE_SOURCES})

target_include_directories(core PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}/include")

target_link_libraries(core PUBLIC crypto db types utils)

ConfigModule(core)

# The C interface (core/core_interface.h) as a shared library, for hosts
# written in other languages. Built from the same sources as `core`, but
# only the Core* functions are exported: every other symbol, including those
# of the statically linked SQLite, libsodium and Rust code, stays hidden.
add_library(core_shared SHARED ${CORE_SOURCES})

set_target_properties(core_shared PROPERTIES
    OUTPUT_NAME password_manager_core
    VERSION ${PROJECT_VERSION}
    SOVERSION ${PROJECT_VERSION_MAJOR}
    C_VISIBILITY_PRESET hidden
    CXX_VISIBILITY_PRESET hidden
    VISIBILITY_INLINES_HIDDEN ON
)

target_compile_definitions(core_shared PRIVATE CORE_BUILDING_SHARED)

target_include_directories(core_shared
    PUBLIC
        "$<BUILD_INTERFACE:${CMAKE_CURRENT_SOURCE_DIR}/include>"
        "$<INSTALL_INTERFACE:${CMAKE_INSTALL_INCLUDEDIR}>"
)

target_link_libraries(core_shared PRIVATE crypto db types utils)

if (APPLE)
    target_link_options(core_shared PRIVATE "LINKER:-exported_symbol,_Core*")
elseif (UNIX)
    target_link_options(core_shared PRIVATE
        "LINKER:--version-script=${PROJECT_SOURCE_DIR}/cmake/core_exports.map"
    )
    # Sanitizer runtimes are linked into executables only, so a sanitized
    # shared library has undefined references to them by design.
    if (NOT SANITIZER_DEFAULT_OPTIONS_SOURCE)
        target_link_options(core_shared PRIVATE "LINKER:--no-undefined")
    endif()
    set_property(TARGET core_shared APPEND PROPERTY
        LINK_DEPENDS "${PROJECT_SOURCE_DIR}/cmake/core_exports.map")
endif()

# Users of the shared library need CORE_USING_SHARED on Windows (dllimport).
target_compile_definitions(core_shared INTERFACE CORE_USING_SHARED)
set_target_properties(core_shared PROPERTIES EXPORT_NAME core)

# --- Installation: the shared library, its C header and a CMake package ---
include(CMakePackageConfigHelpers)

set(CORE_PACKAGE_DIR "${CMAKE_INSTALL_LIBDIR}/cmake/PasswordManagerCore")

install(TARGETS core_shared
    EXPORT PasswordManagerCoreTargets
    RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}"
    LIBRARY DESTINATION "${CMAKE_INSTALL_LIBDIR}"
    ARCHIVE DESTINATION "${CMAKE_INSTALL_LIBDIR}"
)
# Only the C header: it is self-contained and the only supported interface.
install(FILES include/core/core_interface.h
    DESTINATION "${CMAKE_INSTALL_INCLUDEDIR}/core"
)
install(EXPORT PasswordManagerCoreTargets
    NAMESPACE PasswordManager::
    DESTINATION "${CORE_PACKAGE_DIR}"
)
configure_package_config_file(
    "${PROJECT_SOURCE_DIR}/cmake/PasswordManagerCoreConfig.cmake.in"
    "${CMAKE_CURRENT_BINARY_DIR}/PasswordManagerCoreConfig.cmake"
    INSTALL_DESTINATION "${CORE_PACKAGE_DIR}"
)
write_basic_package_version_file(
    "${CMAKE_CURRENT_BINARY_DIR}/PasswordManagerCoreConfigVersion.cmake"
    VERSION ${PROJECT_VERSION}
    COMPATIBILITY SameMajorVersion
)
install(FILES
    "${CMAKE_CURRENT_BINARY_DIR}/PasswordManagerCoreConfig.cmake"
    "${CMAKE_CURRENT_BINARY_DIR}/PasswordManagerCoreConfigVersion.cmake"
    DESTINATION "${CORE_PACKAGE_DIR}"
)
