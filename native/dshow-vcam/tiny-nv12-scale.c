/*
 * Copyright (C) OBS Project Contributors
 * Adapted from obsproject/obs-studio (v33.0.3, commit f2aa9ce69caa7239ef26660b5889de4f53d9880e)
 *   plugins/win-dshow/tiny-nv12-scale.c
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU General Public License as published by
 * the Free Software Foundation, either version 2 of the License, or
 * (at your option) any later version.
 *
 * Modified for AwaCast - Copyright (C) 2026 ShintoKosei (2026-12-08)
 */

#include <string.h>
#include "tiny-nv12-scale.h"

void nv12_scale_init(nv12_scale_t *s, enum target_format format, int dst_cx, int dst_cy, int src_cx, int src_cy)
{
    s->format = format;
    s->src_cx = src_cx;
    s->src_cy = src_cy;
    s->dst_cx = dst_cx;
    s->dst_cy = dst_cy;
}

static void nv12_scale_nearest(nv12_scale_t *s, uint8_t *dst_start, const uint8_t *src)
{
    uint8_t *dst = dst_start;
    const int src_cx = s->src_cx;
    const int src_cy = s->src_cy;
    const int dst_cx = s->dst_cx;
    const int dst_cy = s->dst_cy;

    for (int y = 0; y < dst_cy; y++) {
        const int src_line = y * src_cy / dst_cy * src_cx;
        for (int x = 0; x < dst_cx; x++) {
            const int src_x = x * src_cx / dst_cx;
            *(dst++) = src[src_line + src_x];
        }
    }

    src += src_cx * src_cy;

    const int dst_cx_d2 = dst_cx / 2;
    const int dst_cy_d2 = dst_cy / 2;

    for (int y = 0; y < dst_cy_d2; y++) {
        const int src_line = y * src_cy / dst_cy * src_cx;
        for (int x = 0; x < dst_cx_d2; x++) {
            const int src_x = x * src_cx / dst_cx * 2;
            const int pos = src_line + src_x;
            *(dst++) = src[pos];
            *(dst++) = src[pos + 1];
        }
    }
}

static void nv12_scale_nearest_to_i420(nv12_scale_t *s, uint8_t *dst_start, const uint8_t *src)
{
    uint8_t *dst = dst_start;
    const int src_cx = s->src_cx;
    const int src_cy = s->src_cy;
    const int dst_cx = s->dst_cx;
    const int dst_cy = s->dst_cy;
    const int size = src_cx * src_cy;

    for (int y = 0; y < dst_cy; y++) {
        const int src_line = y * src_cy / dst_cy * src_cx;
        for (int x = 0; x < dst_cx; x++) {
            const int src_x = x * src_cx / dst_cx;
            *(dst++) = src[src_line + src_x];
        }
    }

    src += size;

    const int dst_cx_d2 = dst_cx / 2;
    const int dst_cy_d2 = dst_cy / 2;
    uint8_t *dst2 = dst + dst_cx * dst_cy / 4;

    for (int y = 0; y < dst_cy_d2; y++) {
        const int src_line = y * src_cy / dst_cy * src_cx;
        for (int x = 0; x < dst_cx_d2; x++) {
            const int src_x = x * src_cx / dst_cx * 2;
            const int pos = src_line + src_x;
            *(dst++) = src[pos];
            *(dst2++) = src[pos + 1];
        }
    }
}

static void nv12_convert_to_i420(nv12_scale_t *s, uint8_t *dst_start, const uint8_t *src_start)
{
    const int size = s->src_cx * s->src_cy;
    const int size_d4 = size / 4;

    memcpy(dst_start, src_start, size);

    uint8_t *dst1 = dst_start + size;
    uint8_t *dst2 = dst1 + size_d4;
    uint8_t *dst_end = dst2 + size_d4;
    const uint8_t *src = src_start + size;

    while (dst2 < dst_end) {
        *(dst1++) = *(src++);
        *(dst2++) = *(src++);
    }
}

static void nv12_scale_nearest_to_yuy2(nv12_scale_t *s, uint8_t *dst_start, const uint8_t *src)
{
    uint8_t *dst = dst_start;
    const int src_cx = s->src_cx;
    const int src_cy = s->src_cy;
    const int dst_cx = s->dst_cx;
    const int dst_cy = s->dst_cy;
    const int src_cx_d2 = src_cx / 2;
    const int src_cy_d2 = src_cy / 2;
    const int dst_cx_d2 = dst_cx / 2;
    const int dst_cy_d2 = dst_cy / 2;
    const int size = src_cx * src_cy;

    const uint8_t *src_uv = src + size;
    int uv_flip = 0;

    for (int y = 0; y < dst_cy; y++) {
        const int src_line = y * src_cy / dst_cy * src_cx;
        const int src_line_d2 = y / 2 * src_cy_d2 / dst_cy_d2 * src_cx;

        for (int x = 0; x < dst_cx; x++) {
            const int src_x = x * src_cx / dst_cx;
            const int src_x_d2 = x / 2 * src_cx_d2 / dst_cx_d2;
            const int pos = src_line + src_x;
            const int pos_uv = src_line_d2 + src_x_d2 * 2 + uv_flip;

            *(dst++) = src[pos];
            *(dst++) = src_uv[pos_uv];
            uv_flip ^= 1;
        }
    }
}

static void nv12_convert_to_yuy2(nv12_scale_t *s, uint8_t *dst_start, const uint8_t *src_start)
{
    const int size = s->src_cx * s->src_cy;
    const int size_dst_line = s->src_cx * 2;

    const uint8_t *src_y = src_start;
    const uint8_t *src_uv = src_y + size;
    uint8_t *dst = dst_start;
    uint8_t *dst_end = dst + size * 2;

    while (dst < dst_end) {
        uint8_t *dst_line_end = dst + size_dst_line;
        const uint8_t *src_uv_start = src_uv;
        while (dst < dst_line_end) {
            *(dst++) = *(src_y++);
            *(dst++) = *(src_uv++);
            *(dst++) = *(src_y++);
            *(dst++) = *(src_uv++);
        }

        dst_line_end = dst + size_dst_line;
        src_uv = src_uv_start;
        while (dst < dst_line_end) {
            *(dst++) = *(src_y++);
            *(dst++) = *(src_uv++);
            *(dst++) = *(src_y++);
            *(dst++) = *(src_uv++);
        }
    }
}

void nv12_do_scale(nv12_scale_t *s, uint8_t *dst, const uint8_t *src)
{
    if (s->src_cx == s->dst_cx && s->src_cy == s->dst_cy) {
        if (s->format == TARGET_FORMAT_I420)
            nv12_convert_to_i420(s, dst, src);
        else if (s->format == TARGET_FORMAT_YUY2)
            nv12_convert_to_yuy2(s, dst, src);
        else
            memcpy(dst, src, (size_t)s->src_cx * s->src_cy * 3 / 2);
    } else {
        if (s->format == TARGET_FORMAT_I420)
            nv12_scale_nearest_to_i420(s, dst, src);
        else if (s->format == TARGET_FORMAT_YUY2)
            nv12_scale_nearest_to_yuy2(s, dst, src);
        else
            nv12_scale_nearest(s, dst, src);
    }
}
