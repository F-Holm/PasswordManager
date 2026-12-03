# Fails unless every dynamic symbol LIBRARY defines belongs to the C
# interface (starts with "Core"). Run with: cmake -DNM=<nm> -DLIBRARY=<path> -P
execute_process(
    COMMAND "${NM}" -D --defined-only "${LIBRARY}"
    OUTPUT_VARIABLE symbols
    RESULT_VARIABLE result
)
if (NOT result EQUAL 0)
    message(FATAL_ERROR "${NM} failed on ${LIBRARY}")
endif()
string(REGEX MATCHALL "[^\n]+" lines "${symbols}")
set(core_count 0)
foreach(line IN LISTS lines)
    string(REGEX REPLACE "^.* " "" name "${line}")
    if (name MATCHES "^Core")
        math(EXPR core_count "${core_count} + 1")
    else()
        message(SEND_ERROR "Unexpected exported symbol: ${name}")
    endif()
endforeach()
if (core_count EQUAL 0)
    message(FATAL_ERROR "No Core* symbol exported by ${LIBRARY}")
endif()
message(STATUS "${core_count} Core* symbols exported, nothing else")
