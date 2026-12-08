/*
 * Copyright (C) OBS Project Contributors
 * Adapted from obsproject/obs-studio (v33.0.3, commit f2aa9ce69caa7239ef26660b5889de4f53d9880e)
 *   plugins/win-dshow/tiny-nv12-scale.h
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

enum target_format {
    TARGET_FORMAT_NV12,
    TARGET_FORMAT_I420,
    TARGET_FORMAT_YUY2,
};

struct nv12_scale {
    enum target_format format;

    int src_cx;
    int src_cy;

    int dst_cx;
    int dst_cy;
};

typedef struct nv12_scale nv12_scale_t;

extern void nv12_scale_init(nv12_scale_t *s, enum target_format format, int dst_cx, int dst_cy, int src_cx, int src_cy);
extern void nv12_do_scale(nv12_scale_t *s, uint8_t *dst, const uint8_t *src);

#ifdef __cplusplus
}
#endif
