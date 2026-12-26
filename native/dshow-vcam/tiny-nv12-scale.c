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

#include <stddef.h>
#include <string.h>
#include "tiny-nv12-scale.h"

#define MAX_SCALE_DIM 16384

static bool nv12_scale_params_valid(const nv12_scale_t *s)
{
    if (!s) {
        return false;
    }
    if (s->src_cx < 2 || s->src_cy < 2 || s->dst_cx < 2 || s->dst_cy < 2) {
        return false;
    }
    if (s->src_cx > MAX_SCALE_DIM || s->src_cy > MAX_SCALE_DIM ||
        s->dst_cx > MAX_SCALE_DIM || s->dst_cy > MAX_SCALE_DIM) {
        return false;
    }
    if ((s->src_cx & 1) != 0 || (s->src_cy & 1) != 0 ||
        (s->dst_cx & 1) != 0 || (s->dst_cy & 1) != 0) {
        return false;
    }
    if (s->format != TARGET_FORMAT_NV12 &&
        s->format != TARGET_FORMAT_I420 &&
        s->format != TARGET_FORMAT_YUY2) {
        return false;
    }
    return true;
}

void nv12_scale_init(nv12_scale_t *s, enum target_format format, int dst_cx, int dst_cy, int src_cx, int src_cy)
{
    if (!s) {
        return;
    }
    s->format = format;
    s->src_cx = src_cx;
    s->src_cy = src_cy;
    s->dst_cx = dst_cx;
    s->dst_cy = dst_cy;
}

static void nv12_scale_nearest(const nv12_scale_t *s, uint8_t *dst_start, const uint8_t *src)
{
    uint8_t *dst = dst_start;
    const size_t src_cx = (size_t)s->src_cx;
    const size_t src_cy = (size_t)s->src_cy;
    const size_t dst_cx = (size_t)s->dst_cx;
    const size_t dst_cy = (size_t)s->dst_cy;

    for (size_t y = 0; y < dst_cy; y++) {
        const size_t src_line = ((y * src_cy) / dst_cy) * src_cx;
        for (size_t x = 0; x < dst_cx; x++) {
            const size_t src_x = (x * src_cx) / dst_cx;
            *(dst++) = src[src_line + src_x];
        }
    }

    const uint8_t *src_uv = src + src_cx * src_cy;
    const size_t src_cx_d2 = src_cx / 2;
    const size_t src_cy_d2 = src_cy / 2;
    const size_t dst_cx_d2 = dst_cx / 2;
    const size_t dst_cy_d2 = dst_cy / 2;

    for (size_t y = 0; y < dst_cy_d2; y++) {
        const size_t src_line = ((y * src_cy_d2) / dst_cy_d2) * src_cx;
        for (size_t x = 0; x < dst_cx_d2; x++) {
            const size_t src_x = ((x * src_cx_d2) / dst_cx_d2) * 2;
            const size_t pos = src_line + src_x;
            *(dst++) = src_uv[pos];
            *(dst++) = src_uv[pos + 1];
        }
    }
}

static void nv12_scale_nearest_to_i420(const nv12_scale_t *s, uint8_t *dst_start, const uint8_t *src)
{
    uint8_t *dst = dst_start;
    const size_t src_cx = (size_t)s->src_cx;
    const size_t src_cy = (size_t)s->src_cy;
    const size_t dst_cx = (size_t)s->dst_cx;
    const size_t dst_cy = (size_t)s->dst_cy;
    const size_t src_y_size = src_cx * src_cy;

    for (size_t y = 0; y < dst_cy; y++) {
        const size_t src_line = ((y * src_cy) / dst_cy) * src_cx;
        for (size_t x = 0; x < dst_cx; x++) {
            const size_t src_x = (x * src_cx) / dst_cx;
            *(dst++) = src[src_line + src_x];
        }
    }

    const uint8_t *src_uv = src + src_y_size;
    const size_t src_cx_d2 = src_cx / 2;
    const size_t src_cy_d2 = src_cy / 2;
    const size_t dst_cx_d2 = dst_cx / 2;
    const size_t dst_cy_d2 = dst_cy / 2;
    uint8_t *dst2 = dst + (dst_cx * dst_cy) / 4;

    for (size_t y = 0; y < dst_cy_d2; y++) {
        const size_t src_line = ((y * src_cy_d2) / dst_cy_d2) * src_cx;
        for (size_t x = 0; x < dst_cx_d2; x++) {
            const size_t src_x = ((x * src_cx_d2) / dst_cx_d2) * 2;
            const size_t pos = src_line + src_x;
            *(dst++) = src_uv[pos];
            *(dst2++) = src_uv[pos + 1];
        }
    }
}

static void nv12_convert_to_i420(const nv12_scale_t *s, uint8_t *dst_start, const uint8_t *src_start)
{
    const size_t size = (size_t)s->src_cx * (size_t)s->src_cy;
    const size_t size_d4 = size / 4;

    memcpy(dst_start, src_start, size);

    uint8_t *dst1 = dst_start + size;
    uint8_t *dst2 = dst1 + size_d4;
    const uint8_t *src = src_start + size;

    for (size_t i = 0; i < size_d4; i++) {
        dst1[i] = src[i * 2];
        dst2[i] = src[i * 2 + 1];
    }
}

static void nv12_scale_nearest_to_yuy2(const nv12_scale_t *s, uint8_t *dst_start, const uint8_t *src)
{
    uint8_t *dst = dst_start;
    const size_t src_cx = (size_t)s->src_cx;
    const size_t src_cy = (size_t)s->src_cy;
    const size_t dst_cx = (size_t)s->dst_cx;
    const size_t dst_cy = (size_t)s->dst_cy;
    const size_t src_cx_d2 = src_cx / 2;
    const size_t src_cy_d2 = src_cy / 2;
    const size_t dst_cx_d2 = dst_cx / 2;
    const size_t dst_cy_d2 = dst_cy / 2;
    const uint8_t *src_uv = src + src_cx * src_cy;

    for (size_t y = 0; y < dst_cy; y++) {
        const size_t src_line = ((y * src_cy) / dst_cy) * src_cx;
        const size_t src_line_uv = (((y / 2) * src_cy_d2) / dst_cy_d2) * src_cx;

        for (size_t x = 0; x < dst_cx; x += 2) {
            const size_t src_x0 = (x * src_cx) / dst_cx;
            const size_t src_x1 = ((x + 1) * src_cx) / dst_cx;
            const size_t src_uv_x = (((x / 2) * src_cx_d2) / dst_cx_d2) * 2;
            const size_t pos_uv = src_line_uv + src_uv_x;

            *(dst++) = src[src_line + src_x0];
            *(dst++) = src_uv[pos_uv];
            *(dst++) = src[src_line + src_x1];
            *(dst++) = src_uv[pos_uv + 1];
        }
    }
}

static void nv12_convert_to_yuy2(const nv12_scale_t *s, uint8_t *dst_start, const uint8_t *src_start)
{
    const size_t cx = (size_t)s->src_cx;
    const size_t cy = (size_t)s->src_cy;
    const size_t size = cx * cy;

    const uint8_t *src_y = src_start;
    const uint8_t *src_uv = src_start + size;
    uint8_t *dst = dst_start;

    for (size_t y = 0; y < cy; y += 2) {
        const uint8_t *src_uv_row = src_uv;
        for (size_t x = 0; x < cx; x += 2) {
            *(dst++) = *(src_y++);
            *(dst++) = *(src_uv++);
            *(dst++) = *(src_y++);
            *(dst++) = *(src_uv++);
        }

        src_uv = src_uv_row;
        for (size_t x = 0; x < cx; x += 2) {
            *(dst++) = *(src_y++);
            *(dst++) = *(src_uv++);
            *(dst++) = *(src_y++);
            *(dst++) = *(src_uv++);
        }
    }
}

void nv12_do_scale(nv12_scale_t *s, uint8_t *dst, const uint8_t *src)
{
    if (!dst || !src || !nv12_scale_params_valid(s)) {
        return;
    }

    if (s->src_cx == s->dst_cx && s->src_cy == s->dst_cy) {
        if (s->format == TARGET_FORMAT_I420) {
            nv12_convert_to_i420(s, dst, src);
        } else if (s->format == TARGET_FORMAT_YUY2) {
            nv12_convert_to_yuy2(s, dst, src);
        } else {
            const size_t y_size = (size_t)s->src_cx * (size_t)s->src_cy;
            memcpy(dst, src, y_size + y_size / 2);
        }
    } else {
        if (s->format == TARGET_FORMAT_I420) {
            nv12_scale_nearest_to_i420(s, dst, src);
        } else if (s->format == TARGET_FORMAT_YUY2) {
            nv12_scale_nearest_to_yuy2(s, dst, src);
        } else {
            nv12_scale_nearest(s, dst, src);
        }
    }
}
