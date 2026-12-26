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
#include <limits.h>
#include <stdbool.h>
#include "sleepto.h"

#ifndef CREATE_WAITABLE_TIMER_MANUAL_RESET
#define CREATE_WAITABLE_TIMER_MANUAL_RESET 0x00000001
#endif

#ifndef CREATE_WAITABLE_TIMER_HIGH_RESOLUTION
#define CREATE_WAITABLE_TIMER_HIGH_RESOLUTION 0x00000002
#endif

static volatile LONG64 g_clock_freq = 0;

static inline uint64_t get_clockfreq(void)
{
    LONG64 cached = InterlockedCompareExchange64(&g_clock_freq, 0, 0);
    if (cached > 0) {
        return (uint64_t)cached;
    }

    LARGE_INTEGER freq;
    if (!QueryPerformanceFrequency(&freq) || freq.QuadPart <= 0) {
        return 0;
    }

    InterlockedCompareExchange64(&g_clock_freq, freq.QuadPart, 0);
    return (uint64_t)freq.QuadPart;
}

uint64_t gettime_100ns(void)
{
    LARGE_INTEGER current_time;
    const uint64_t freq = get_clockfreq();
    if (freq == 0) {
        return 0;
    }

    if (!QueryPerformanceCounter(&current_time) || current_time.QuadPart <= 0) {
        return 0;
    }

    const uint64_t qpc = (uint64_t)current_time.QuadPart;
    const uint64_t sec = qpc / freq;
    const uint64_t rem = qpc % freq;
    if (freq <= (UINT64_MAX / 10000000ULL)) {
        return sec * 10000000ULL + (rem * 10000000ULL) / freq;
    }
    return sec * 10000000ULL + (uint64_t)(((double)rem * 10000000.0) / (double)freq);
}

void *sleepto_create_timer(void)
{
    const DWORD access = SYNCHRONIZE | TIMER_MODIFY_STATE;
    HANDLE timer = CreateWaitableTimerExW(
        NULL, NULL,
        CREATE_WAITABLE_TIMER_MANUAL_RESET | CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
        access);
    if (!timer) {
        timer = CreateWaitableTimerW(NULL, TRUE, NULL);
    }
    return (void *)timer;
}

bool sleepto_100ns_interruptible(uint64_t time_target, void *stop_event_ptr, void *waitable_timer_ptr)
{
    HANDLE stop_event = (HANDLE)stop_event_ptr;
    HANDLE timer = (HANDLE)waitable_timer_ptr;

    if (stop_event && WaitForSingleObject(stop_event, 0) != WAIT_TIMEOUT) {
        return false;
    }

    uint64_t t = gettime_100ns();
    if (t >= time_target) {
        return false;
    }

    uint64_t delta = time_target - t;
    if (timer) {
        LARGE_INTEGER due;
        const uint64_t max_due = (uint64_t)LLONG_MAX;
        due.QuadPart = -(LONGLONG)(delta > max_due ? max_due : delta);
        if (SetWaitableTimer(timer, &due, 0, NULL, NULL, FALSE)) {
            if (stop_event) {
                HANDLE handles[2] = {stop_event, timer};
                DWORD wr = WaitForMultipleObjects(2, handles, FALSE, INFINITE);
                if (wr == WAIT_OBJECT_0 + 1) {
                    return true;
                }
                CancelWaitableTimer(timer);
                return false;
            }
            DWORD wr = WaitForSingleObject(timer, INFINITE);
            if (wr == WAIT_OBJECT_0) {
                return true;
            }
            CancelWaitableTimer(timer);
            return false;
        }
    }

    for (;;) {
        if (stop_event && WaitForSingleObject(stop_event, 0) != WAIT_TIMEOUT) {
            return false;
        }
        t = gettime_100ns();
        if (t >= time_target) {
            return true;
        }
        uint64_t remaining_ms = (time_target - t) / 10000ULL;
        if (remaining_ms > 1) {
            DWORD wait_ms = (remaining_ms - 1 > 60000ULL) ? 60000U : (DWORD)(remaining_ms - 1);
            if (stop_event) {
                DWORD wr = WaitForSingleObject(stop_event, wait_ms);
                if (wr != WAIT_TIMEOUT) {
                    return false;
                }
            } else {
                Sleep(wait_ms);
            }
        } else {
            SwitchToThread();
        }
    }
}

bool sleepto_100ns(uint64_t time_target)
{
    return sleepto_100ns_interruptible(time_target, NULL, NULL);
}
