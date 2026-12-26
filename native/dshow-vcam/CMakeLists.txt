cmake_minimum_required(VERSION 3.16)
project(awacast_dshow_vcam VERSION 1.1.0 LANGUAGES C CXX)

add_library(awacast-dshow-vcam SHARED
    shared-memory-queue.h
    shared-memory-queue.c
    tiny-nv12-scale.h
    tiny-nv12-scale.c
    sleepto.h
    sleepto.c
    vcam_raii.hpp
    awacast_dshow_filter.cpp
    awacast-dshow-vcam.def
)

set_target_properties(awacast-dshow-vcam PROPERTIES
    CXX_STANDARD 17
    CXX_STANDARD_REQUIRED ON
    C_STANDARD 11
    PREFIX ""
    OUTPUT_NAME "awacast-dshow-vcam"
)

if(MSVC)
    target_compile_options(awacast-dshow-vcam PRIVATE /W4)
endif()

target_compile_definitions(awacast-dshow-vcam PRIVATE
    UNICODE
    _UNICODE
    NOMINMAX
    WIN32_LEAN_AND_MEAN
)

target_link_libraries(awacast-dshow-vcam PRIVATE
    ole32
    oleaut32
    uuid
    strmiids
    advapi32
)
