/*
 * Copyright (C) OBS Project Contributors
 * Adapted from obsproject/obs-studio (v33.0.3, commit f2aa9ce69caa7239ef26660b5889de4f53d9880e)
 *   plugins/win-dshow/virtualcam-module/sleepto.c
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU General Public License as published by
 * the Free Software Foundation, either version 2 of the License, or
 * (at your option) any later version.
 *
 * Modified for AwaCast - Copyright (C) 2026 ShintoKosei (2026-12-08)
 */

#include <windows.h>
#include <stdbool.h>
#include "sleepto.h"

static bool have_clockfreq = false;
static LARGE_INTEGER clock_freq;

static inline uint64_t get_clockfreq(void)
{
    if (!have_clockfreq) {
        QueryPerformanceFrequency(&clock_freq);
        have_clockfreq = true;
    }
    return (uint64_t)clock_freq.QuadPart;
}

uint64_t gettime_100ns(void)
{
    LARGE_INTEGER current_time;
    double time_val;

    QueryPerformanceCounter(&current_time);
    time_val = (double)current_time.QuadPart;
    time_val *= 10000000.0;
    time_val /= (double)get_clockfreq();

    return (uint64_t)time_val;
}

bool sleepto_100ns(uint64_t time_target)
{
    uint64_t t = gettime_100ns();
    uint32_t milliseconds;

    if (t >= time_target)
        return false;

    milliseconds = (uint32_t)((time_target - t) / 10000);
    if (milliseconds > 1)
        Sleep(milliseconds - 1);

    for (;;) {
        t = gettime_100ns();
        if (t >= time_target)
            return true;
        Sleep(0);
    }
}
