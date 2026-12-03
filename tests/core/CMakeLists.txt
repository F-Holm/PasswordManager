add_executable(core_test
    core_test.cc
    core_interface_test.cc
    password_generator_test.cc
    concurrency_test.cc
    process_hardening_test.cc
    vault_export_test.cc
    c_header_test.c
)

# Compile the C smoke test as strict C99 so any C++-only construct in
# core/core_interface.h breaks the build.
if(NOT MSVC)
    set_source_files_properties(c_header_test.c PROPERTIES
        COMPILE_OPTIONS "-std=c99;-pedantic-errors;-Wall;-Werror")
endif()

target_link_libraries(core_test PRIVATE core)

ConfigTest(core_test)

# The shared library, used from plain C through its exports only.
add_executable(shared_library_test shared_library_test.c)
target_link_libraries(shared_library_test PRIVATE core_shared)
target_compile_definitions(shared_library_test PRIVATE CORE_USING_SHARED)
if(SANITIZER_DEFAULT_OPTIONS_SOURCE)
    target_sources(shared_library_test PRIVATE "${SANITIZER_DEFAULT_OPTIONS_SOURCE}")
endif()
if(NOT MSVC)
    set_source_files_properties(shared_library_test.c PROPERTIES
        COMPILE_OPTIONS "-std=c99;-pedantic-errors;-Wall;-Werror")
endif()
if(WIN32)
    # Windows only finds the DLL next to the executable.
    add_custom_command(TARGET shared_library_test POST_BUILD
        COMMAND ${CMAKE_COMMAND} -E copy_if_different
            $<TARGET_RUNTIME_DLLS:shared_library_test>
            $<TARGET_FILE_DIR:shared_library_test>
        COMMAND_EXPAND_LISTS
    )
endif()
add_test(NAME SharedLibraryTest COMMAND shared_library_test)

if(CMAKE_SYSTEM_NAME STREQUAL "Linux")
    find_program(NM_EXECUTABLE NAMES nm llvm-nm)
    if(NM_EXECUTABLE)
        add_test(NAME SharedLibraryExportsOnlyTheCInterface
            COMMAND ${CMAKE_COMMAND}
                -DNM=${NM_EXECUTABLE}
                -DLIBRARY=$<TARGET_FILE:core_shared>
                -P ${CMAKE_CURRENT_SOURCE_DIR}/check_exports.cmake
        )
    endif()
endif()
