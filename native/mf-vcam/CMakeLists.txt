cmake_minimum_required(VERSION 3.16)
project(awacast_mf_vcam VERSION 1.1.0 LANGUAGES C CXX)

add_library(awacast-mf-vcam SHARED
    ../dshow-vcam/shared-memory-queue.h
    ../dshow-vcam/shared-memory-queue.c
    ../dshow-vcam/tiny-nv12-scale.h
    ../dshow-vcam/tiny-nv12-scale.c
    ../dshow-vcam/sleepto.h
    ../dshow-vcam/sleepto.c
    ../dshow-vcam/vcam_raii.hpp
    awacast_mf_vcam.cpp
    awacast-mf-vcam.def
)

set_target_properties(awacast-mf-vcam PROPERTIES
    CXX_STANDARD 17
    CXX_STANDARD_REQUIRED ON
    C_STANDARD 11
    PREFIX ""
    OUTPUT_NAME "awacast-mf-vcam"
)

if(MSVC)
    target_compile_options(awacast-mf-vcam PRIVATE /W4)
endif()

target_include_directories(awacast-mf-vcam PRIVATE
    "${CMAKE_CURRENT_SOURCE_DIR}/../dshow-vcam"
)

target_compile_definitions(awacast-mf-vcam PRIVATE
    UNICODE
    _UNICODE
    NOMINMAX
    WIN32_LEAN_AND_MEAN
)

target_link_libraries(awacast-mf-vcam PRIVATE
    ole32
    oleaut32
    uuid
    mfplat
    mfuuid
    mf
    advapi32
)
