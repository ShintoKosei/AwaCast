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
#include <aclapi.h>
#include <sddl.h>
#include <stdlib.h>
#include <string.h>
#include "shared-memory-queue.h"
#include "tiny-nv12-scale.h"

#define VIDEO_NAME L"AwaCastVideoQueue"
/* Strictly read-only (GR) for FrameServer (LS), AppContainer (AC), and Win11 LPAC (S-1-15-2-2). */
#define VIDEO_QUEUE_SDDL L"D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;IU)(A;;GR;;;LS)(A;;GR;;;AC)(A;;GR;;;S-1-15-2-2)"
#define MAX_QUEUE_DIM 16384u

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
    size_t mapped_bytes;
    uint64_t *ts[3];
    uint8_t *frame[3];
    long last_inc;
    int dup_counter;
    bool is_writer;
    bool can_write_heartbeat;
};

#define ALIGN_SIZE(size, align) size = (((size) + (align - 1)) & (~(align - 1)))
#define FRAME_HEADER_SIZE 32

static bool verify_mapping_owned_by_current_user(HANDLE handle)
{
    PSID owner_sid = NULL;
    PSECURITY_DESCRIPTOR sd = NULL;
    if (GetSecurityInfo(handle, SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION,
                        &owner_sid, NULL, NULL, NULL, &sd) != ERROR_SUCCESS ||
        owner_sid == NULL || sd == NULL) {
        if (sd) LocalFree(sd);
        return false;
    }

    HANDLE token = NULL;
    bool owned = false;
    if (OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) {
        DWORD needed = 0;
        /* Check TokenOwner first (elevated admin tokens create objects owned by BUILTIN\Administrators). */
        GetTokenInformation(token, TokenOwner, NULL, 0, &needed);
        if (needed >= sizeof(TOKEN_OWNER)) {
            TOKEN_OWNER *to = (TOKEN_OWNER *)malloc(needed);
            if (to) {
                if (GetTokenInformation(token, TokenOwner, to, needed, &needed) &&
                    to->Owner != NULL && EqualSid(owner_sid, to->Owner) != 0) {
                    owned = true;
                }
                free(to);
            }
        }
        if (!owned) {
            needed = 0;
            GetTokenInformation(token, TokenUser, NULL, 0, &needed);
            if (needed >= sizeof(TOKEN_USER)) {
                TOKEN_USER *tu = (TOKEN_USER *)malloc(needed);
                if (tu) {
                    if (GetTokenInformation(token, TokenUser, tu, needed, &needed) &&
                        tu->User.Sid != NULL && EqualSid(owner_sid, tu->User.Sid) != 0) {
                        owned = true;
                    }
                    free(tu);
                }
            }
        }
        CloseHandle(token);
    }
    LocalFree(sd);
    return owned;
}

video_queue_t *video_queue_create(uint32_t cx, uint32_t cy, uint64_t interval)
{
    struct video_queue vq = {0};
    struct video_queue *pvq;
    if (cx < 4 || cy < 4 || cx > MAX_QUEUE_DIM || cy > MAX_QUEUE_DIM || (cx & 1u) || (cy & 1u)) {
        return NULL;
    }
    uint64_t frame_size_u64 = ((uint64_t)cx * (uint64_t)cy * 3u) / 2u;
    uint64_t size_u64 = sizeof(struct queue_header);
    ALIGN_SIZE(size_u64, 32);

    uint32_t offset_frame[3];
    for (size_t i = 0; i < 3; i++) {
        if (size_u64 > 0x7FFFFFFFull) {
            return NULL;
        }
        offset_frame[i] = (uint32_t)size_u64;
        size_u64 += frame_size_u64 + FRAME_HEADER_SIZE;
        ALIGN_SIZE(size_u64, 32);
    }
    if (size_u64 > 0x7FFFFFFFull) {
        return NULL;
    }
    DWORD size = (DWORD)size_u64;

    struct queue_header header = {0};
    header.state = SHARED_QUEUE_STATE_STARTING;
    header.cx = cx;
    header.cy = cy;
    header.interval = interval;
    vq.is_writer = true;

    for (size_t i = 0; i < 3; i++) {
        header.offsets[i] = offset_frame[i];
    }

    PSECURITY_DESCRIPTOR pSD = NULL;
    SECURITY_ATTRIBUTES sa = {0};
    SECURITY_ATTRIBUTES *psa = NULL;
    if (ConvertStringSecurityDescriptorToSecurityDescriptorW(
            VIDEO_QUEUE_SDDL, SDDL_REVISION_1, &pSD, NULL) &&
        pSD != NULL) {
        sa.nLength = sizeof(sa);
        sa.lpSecurityDescriptor = pSD;
        sa.bInheritHandle = FALSE;
        psa = &sa;
    }

    vq.handle = CreateFileMappingW(INVALID_HANDLE_VALUE, psa, PAGE_READWRITE, 0, size, VIDEO_NAME);
    DWORD create_err = GetLastError();
    if (pSD != NULL) {
        LocalFree(pSD);
    }
    if (!vq.handle) {
        return NULL;
    }
    if (create_err == ERROR_ALREADY_EXISTS && !verify_mapping_owned_by_current_user(vq.handle)) {
        CloseHandle(vq.handle);
        return NULL;
    }

    vq.header = (struct queue_header *)MapViewOfFile(vq.handle, FILE_MAP_ALL_ACCESS, 0, 0, 0);
    if (!vq.header) {
        CloseHandle(vq.handle);
        return NULL;
    }
    MEMORY_BASIC_INFORMATION mbi;
    memset(&mbi, 0, sizeof(mbi));
    if (VirtualQuery(vq.header, &mbi, sizeof(mbi)) == 0 || mbi.RegionSize < (size_t)size) {
        UnmapViewOfFile(vq.header);
        CloseHandle(vq.handle);
        return NULL;
    }
    vq.mapped_bytes = mbi.RegionSize;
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

    /* Consumers strictly map read-only; never request FILE_MAP_WRITE / FILE_MAP_ALL_ACCESS. */
    vq.handle = OpenFileMappingW(FILE_MAP_READ, FALSE, VIDEO_NAME);
    if (!vq.handle) {
        return NULL;
    }
    vq.header = (struct queue_header *)MapViewOfFile(vq.handle, FILE_MAP_READ, 0, 0, 0);
    if (!vq.header) {
        CloseHandle(vq.handle);
        return NULL;
    }
    vq.can_write_heartbeat = false;

    MEMORY_BASIC_INFORMATION mbi;
    memset(&mbi, 0, sizeof(mbi));
    if (VirtualQuery(vq.header, &mbi, sizeof(mbi)) == 0 ||
        mbi.RegionSize < sizeof(struct queue_header)) {
        UnmapViewOfFile(vq.header);
        CloseHandle(vq.handle);
        return NULL;
    }
    vq.mapped_bytes = mbi.RegionSize;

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

static bool video_queue_validate_layout(const struct video_queue *vq)
{
    if (!vq || !vq->header || vq->mapped_bytes < sizeof(struct queue_header)) {
        return false;
    }
    uint32_t cx = vq->header->cx;
    uint32_t cy = vq->header->cy;
    if (cx < 4 || cy < 4 || cx > MAX_QUEUE_DIM || cy > MAX_QUEUE_DIM || (cx & 1u) || (cy & 1u)) {
        return false;
    }
    uint64_t frame_size = ((uint64_t)cx * (uint64_t)cy * 3u) / 2u;
    uint64_t mapped = (uint64_t)vq->mapped_bytes;
    for (size_t i = 0; i < 3; i++) {
        uint64_t off = (uint64_t)vq->header->offsets[i];
        if (off < sizeof(struct queue_header)) {
            return false;
        }
        if (off > mapped || FRAME_HEADER_SIZE + frame_size > mapped - off) {
            return false;
        }
    }
    return true;
}

enum queue_state video_queue_state(video_queue_t *vq)
{
    if (!vq || !vq->header) {
        return SHARED_QUEUE_STATE_INVALID;
    }

    enum queue_state state = (enum queue_state)vq->header->state;
    if (!vq->ready_to_read && state == SHARED_QUEUE_STATE_READY) {
        if (!video_queue_validate_layout(vq)) {
            return SHARED_QUEUE_STATE_INVALID;
        }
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
    if (!vq || !vq->header || !vq->ready_to_read) {
        return false;
    }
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
