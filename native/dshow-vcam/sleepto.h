/*
 * Copyright (C) OBS Project Contributors
 * Adapted from obsproject/obs-studio (v33.0.3, commit f2aa9ce69caa7239ef26660b5889de4f53d9880e)
 *   plugins/win-dshow/virtualcam-module/sleepto.h
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU General Public License as published by
 * the Free Software Foundation, either version 2 of the License, or
 * (at your option) any later version.
 *
 * Modified for AwaCast - Copyright (C) 2026 ShintoKosei (2026-12-08)
 */

#pragma once

#include <stdint.h>
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

extern uint64_t gettime_100ns(void);
extern bool sleepto_100ns(uint64_t time_target);
extern void *sleepto_create_timer(void);
extern bool sleepto_100ns_interruptible(uint64_t time_target, void *stop_event, void *waitable_timer);

#ifdef __cplusplus
}
#endif
