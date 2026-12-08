/*
 * Copyright (C) OBS Project Contributors
 * Adapted from obsproject/obs-studio (v33.0.3, commit f2aa9ce69caa7239ef26660b5889de4f53d9880e)
 *   plugins/win-dshow/shared-memory-queue.c
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU General Public License as published by
 * the Free Software Foundation, either version 2 of the License, or
 * (at your option) any later version.
 *
 * Modified for AwaCast - Copyright (C) 2026 ShintoKosei (2026-12-08)
 *   - Renamed shared memory mapping to AwaCastVideoQueue.
 *   - Added permissive NULL-DACL security descriptor for cross-process / FrameServer readers.
 *   - Added consumer heartbeat counter in reserved[0] and stride-safe row copy.
 */

#include <windows.h>
#include <stdlib.h>
#include <string.h>
#include "shared-memory-queue.h"
#include "tiny-nv12-scale.h"

#define VIDEO_NAME L"AwaCastVideoQueue"

enum queue_type {
    SHARED_QUEUE_TYPE_VIDEO,
};

struct queue_header {
    volatile uint32_t write_idx;
    volatile uint32_t read_idx;
    volatile uint32_t state;

    uint32_t offsets[3];

    uint32_t type;

    uint32_t cx;
    uint32_t cy;
    uint64_t interval;

    volatile uint32_t reserved[8];
};

struct video_queue {
    HANDLE handle;
    bool ready_to_read;
    struct queue_header *header;
    uint64_t *ts[3];
    uint8_t *frame[3];
    long last_inc;
    int dup_counter;
    bool is_writer;
    bool can_write_heartbeat;
};

#define ALIGN_SIZE(size, align) size = (((size) + (align - 1)) & (~(align - 1)))
#define FRAME_HEADER_SIZE 32

video_queue_t *video_queue_create(uint32_t cx, uint32_t cy, uint64_t interval)
{
    struct video_queue vq = {0};
    struct video_queue *pvq;
    DWORD frame_size = cx * cy * 3 / 2;
    uint32_t offset_frame[3];
    DWORD size;

    size = sizeof(struct queue_header);
    ALIGN_SIZE(size, 32);

    offset_frame[0] = size;
    size += frame_size + FRAME_HEADER_SIZE;
    ALIGN_SIZE(size, 32);

    offset_frame[1] = size;
    size += frame_size + FRAME_HEADER_SIZE;
    ALIGN_SIZE(size, 32);

    offset_frame[2] = size;
    size += frame_size + FRAME_HEADER_SIZE;
    ALIGN_SIZE(size, 32);

    struct queue_header header = {0};
    header.state = SHARED_QUEUE_STATE_STARTING;
    header.cx = cx;
    header.cy = cy;
    header.interval = interval;
    vq.is_writer = true;

    for (size_t i = 0; i < 3; i++) {
        header.offsets[i] = offset_frame[i];
    }

    vq.handle = OpenFileMappingW(FILE_MAP_READ, FALSE, VIDEO_NAME);
    if (vq.handle) {
        CloseHandle(vq.handle);
        return NULL;
    }

    SECURITY_DESCRIPTOR sd;
    SECURITY_ATTRIBUTES sa = {0};
    SECURITY_ATTRIBUTES *psa = NULL;
    if (InitializeSecurityDescriptor(&sd, SECURITY_DESCRIPTOR_REVISION) &&
        SetSecurityDescriptorDacl(&sd, TRUE, NULL, FALSE)) {
        sa.nLength = sizeof(sa);
        sa.lpSecurityDescriptor = &sd;
        sa.bInheritHandle = FALSE;
        psa = &sa;
    }

    vq.handle = CreateFileMappingW(INVALID_HANDLE_VALUE, psa, PAGE_READWRITE, 0, size, VIDEO_NAME);
    if (!vq.handle) {
        return NULL;
    }

    vq.header = (struct queue_header *)MapViewOfFile(vq.handle, FILE_MAP_ALL_ACCESS, 0, 0, 0);
    if (!vq.header) {
        CloseHandle(vq.handle);
        return NULL;
    }
    memcpy(vq.header, &header, sizeof(header));

    for (size_t i = 0; i < 3; i++) {
        uint32_t off = offset_frame[i];
        vq.ts[i] = (uint64_t *)(((uint8_t *)vq.header) + off);
        vq.frame[i] = ((uint8_t *)vq.header) + off + FRAME_HEADER_SIZE;
    }
    pvq = (struct video_queue *)malloc(sizeof(vq));
    if (!pvq) {
        UnmapViewOfFile(vq.header);
        CloseHandle(vq.handle);
        return NULL;
    }
    memcpy(pvq, &vq, sizeof(vq));
    return pvq;
}

video_queue_t *video_queue_open(void)
{
    struct video_queue vq = {0};

    vq.handle = OpenFileMappingW(FILE_MAP_ALL_ACCESS, FALSE, VIDEO_NAME);
    if (vq.handle) {
        vq.header = (struct queue_header *)MapViewOfFile(vq.handle, FILE_MAP_ALL_ACCESS, 0, 0, 0);
        if (vq.header) {
            vq.can_write_heartbeat = true;
        } else {
            CloseHandle(vq.handle);
            vq.handle = NULL;
        }
    }

    if (!vq.handle) {
        vq.handle = OpenFileMappingW(FILE_MAP_READ, FALSE, VIDEO_NAME);
        if (!vq.handle) {
            return NULL;
        }
        vq.header = (struct queue_header *)MapViewOfFile(vq.handle, FILE_MAP_READ, 0, 0, 0);
        if (!vq.header) {
            CloseHandle(vq.handle);
            return NULL;
        }
    }

    struct video_queue *pvq = (struct video_queue *)malloc(sizeof(vq));
    if (!pvq) {
        UnmapViewOfFile(vq.header);
        CloseHandle(vq.handle);
        return NULL;
    }
    memcpy(pvq, &vq, sizeof(vq));
    return pvq;
}

void video_queue_close(video_queue_t *vq)
{
    if (!vq) {
        return;
    }
    if (vq->is_writer) {
        vq->header->state = SHARED_QUEUE_STATE_STOPPING;
    }

    UnmapViewOfFile(vq->header);
    CloseHandle(vq->handle);
    free(vq);
}

void video_queue_get_info(video_queue_t *vq, uint32_t *cx, uint32_t *cy, uint64_t *interval)
{
    struct queue_header *qh = vq->header;
    *cx = qh->cx;
    *cy = qh->cy;
    *interval = qh->interval;
}

void video_queue_touch_heartbeat(video_queue_t *vq)
{
    if (vq && vq->header && vq->can_write_heartbeat) {
        InterlockedIncrement((volatile LONG *)&vq->header->reserved[0]);
    }
}

#define get_idx(inc) ((unsigned long)(inc) % 3)

void video_queue_write(video_queue_t *vq, uint8_t **data, uint32_t *linesize, uint64_t timestamp)
{
    struct queue_header *qh = vq->header;
    long inc = ++qh->write_idx;

    unsigned long idx = get_idx(inc);
    uint32_t cx = qh->cx;
    uint32_t cy = qh->cy;
    uint8_t *dst_y = vq->frame[idx];
    uint8_t *dst_uv = dst_y + (size_t)cx * cy;

    *vq->ts[idx] = timestamp;
    if (linesize[0] == cx) {
        memcpy(dst_y, data[0], (size_t)cx * cy);
    } else {
        for (uint32_t y = 0; y < cy; y++) {
            memcpy(dst_y + (size_t)y * cx, data[0] + (size_t)y * linesize[0], cx);
        }
    }

    uint32_t uv_h = cy / 2;
    if (linesize[1] == cx) {
        memcpy(dst_uv, data[1], (size_t)cx * uv_h);
    } else {
        for (uint32_t y = 0; y < uv_h; y++) {
            memcpy(dst_uv + (size_t)y * cx, data[1] + (size_t)y * linesize[1], cx);
        }
    }

    MemoryBarrier();
    qh->read_idx = inc;
    qh->state = SHARED_QUEUE_STATE_READY;
}

enum queue_state video_queue_state(video_queue_t *vq)
{
    if (!vq) {
        return SHARED_QUEUE_STATE_INVALID;
    }

    enum queue_state state = (enum queue_state)vq->header->state;
    if (!vq->ready_to_read && state == SHARED_QUEUE_STATE_READY) {
        for (size_t i = 0; i < 3; i++) {
            size_t off = vq->header->offsets[i];
            vq->ts[i] = (uint64_t *)(((uint8_t *)vq->header) + off);
            vq->frame[i] = ((uint8_t *)vq->header) + off + FRAME_HEADER_SIZE;
        }
        vq->ready_to_read = true;
    }

    return state;
}

bool video_queue_read(video_queue_t *vq, nv12_scale_t *scale, void *dst, uint64_t *ts)
{
    struct queue_header *qh = vq->header;
    long inc = qh->read_idx;

    if (qh->state == SHARED_QUEUE_STATE_STOPPING) {
        return false;
    }

    video_queue_touch_heartbeat(vq);

    if (inc == vq->last_inc) {
        if (++vq->dup_counter == 10) {
            return false;
        }
    } else {
        vq->dup_counter = 0;
        vq->last_inc = inc;
    }

    unsigned long idx = get_idx(inc);
    *ts = *vq->ts[idx];

    nv12_do_scale(scale, (uint8_t *)dst, vq->frame[idx]);
    return true;
}
