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
 *   - Added scoped SDDL security descriptor for cross-process / FrameServer readers.
 *   - Added consumer heartbeat counter in reserved[0] and stride-safe row copy.
 *   - Hardened untrusted SHM header snapshot validation & bounds checks.
 */

#include <windows.h>
#include <aclapi.h>
#include <sddl.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include "shared-memory-queue.h"
#include "tiny-nv12-scale.h"

#define VIDEO_NAME L"AwaCastVideoQueue"
/* Strictly read-only (GR) for FrameServer (LS), AppContainer (AC), and Win11 LPAC (S-1-15-2-2). */
#define VIDEO_QUEUE_SDDL L"D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;IU)(A;;GR;;;LS)(A;;GR;;;AC)(A;;GR;;;S-1-15-2-2)"
#define MIN_QUEUE_DIM 4u
#define MAX_QUEUE_DIM 16384u
#define MAX_DUP_FRAMES 10

enum queue_type {
    SHARED_QUEUE_TYPE_VIDEO = 0,
};

/* Frozen binary wire layout shared with core/src/vc_windows.rs (QueueHeader). */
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

_Static_assert(sizeof(struct queue_header) == 80, "queue_header ABI size mismatch");
_Static_assert(offsetof(struct queue_header, write_idx) == 0, "write_idx offset mismatch");
_Static_assert(offsetof(struct queue_header, read_idx) == 4, "read_idx offset mismatch");
_Static_assert(offsetof(struct queue_header, state) == 8, "state offset mismatch");
_Static_assert(offsetof(struct queue_header, offsets) == 12, "offsets offset mismatch");
_Static_assert(offsetof(struct queue_header, type) == 24, "type offset mismatch");
_Static_assert(offsetof(struct queue_header, cx) == 28, "cx offset mismatch");
_Static_assert(offsetof(struct queue_header, cy) == 32, "cy offset mismatch");
_Static_assert(offsetof(struct queue_header, interval) == 40, "interval offset mismatch");
_Static_assert(offsetof(struct queue_header, reserved) == 48, "reserved offset mismatch");

struct video_queue {
    HANDLE handle;
    bool ready_to_read;
    struct queue_header *header;
    size_t mapped_bytes;
    uint64_t *ts[3];
    uint8_t *frame[3];
    uint32_t validated_offsets[3];
    uint32_t validated_cx;
    uint32_t validated_cy;
    uint64_t validated_interval;
    uint32_t last_inc;
    bool has_last_inc;
    int dup_counter;
    bool is_writer;
    bool can_write_heartbeat;
};

#define ALIGN_SIZE(size, align) size = (((size) + ((align) - 1u)) & (~((align) - 1u)))
#define FRAME_HEADER_SIZE 32u

static inline uint32_t shm_load_acquire_u32(const volatile uint32_t *ptr)
{
    uint32_t val = *ptr;
    MemoryBarrier();
    return val;
}

static inline uint32_t shm_load_plain_u32(const uint32_t *ptr)
{
    return *(const volatile uint32_t *)ptr;
}

static inline uint64_t shm_load_plain_u64(const uint64_t *ptr)
{
    uint64_t val = 0;
    const volatile uint8_t *src = (const volatile uint8_t *)ptr;
    uint8_t *dst = (uint8_t *)&val;
    for (size_t i = 0; i < sizeof(val); i++) {
        dst[i] = src[i];
    }
    return val;
}

static inline void shm_store_release_u32(volatile uint32_t *ptr, uint32_t val)
{
    MemoryBarrier();
    *ptr = val;
}

static bool dims_are_valid(uint32_t cx, uint32_t cy)
{
    return cx >= MIN_QUEUE_DIM && cy >= MIN_QUEUE_DIM &&
           cx <= MAX_QUEUE_DIM && cy <= MAX_QUEUE_DIM &&
           (cx & 1u) == 0u && (cy & 1u) == 0u;
}

static bool compute_nv12_frame_size(uint32_t cx, uint32_t cy, uint64_t *out_bytes)
{
    if (!dims_are_valid(cx, cy) || !out_bytes) {
        return false;
    }
    const uint64_t y_bytes = (uint64_t)cx * (uint64_t)cy;
    const uint64_t uv_bytes = y_bytes / 2u;
    if (y_bytes > UINT64_MAX - uv_bytes) {
        return false;
    }
    *out_bytes = y_bytes + uv_bytes;
    return true;
}

static bool query_mapped_region(const void *base, size_t min_bytes, size_t *out_bytes)
{
    MEMORY_BASIC_INFORMATION mbi;
    memset(&mbi, 0, sizeof(mbi));
    if (VirtualQuery(base, &mbi, sizeof(mbi)) == 0) {
        return false;
    }
    if (mbi.State != MEM_COMMIT) {
        return false;
    }
    if ((mbi.Protect & (PAGE_NOACCESS | PAGE_GUARD)) != 0) {
        return false;
    }
    if (mbi.RegionSize < min_bytes) {
        return false;
    }
    if (out_bytes) {
        *out_bytes = mbi.RegionSize;
    }
    return true;
}

static bool verify_mapping_owned_by_current_user(HANDLE handle)
{
    PSID owner_sid = NULL;
    PSECURITY_DESCRIPTOR sd = NULL;
    if (GetSecurityInfo(handle, SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION,
                        &owner_sid, NULL, NULL, NULL, &sd) != ERROR_SUCCESS ||
        owner_sid == NULL || sd == NULL) {
        if (sd) {
            LocalFree(sd);
        }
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
    struct video_queue vq;
    memset(&vq, 0, sizeof(vq));

    uint64_t frame_size_u64 = 0;
    if (!compute_nv12_frame_size(cx, cy, &frame_size_u64)) {
        return NULL;
    }

    uint64_t size_u64 = sizeof(struct queue_header);
    ALIGN_SIZE(size_u64, 32ULL);

    uint32_t offset_frame[3];
    for (size_t i = 0; i < 3; i++) {
        if (size_u64 > 0x7FFFFFFFULL) {
            return NULL;
        }
        offset_frame[i] = (uint32_t)size_u64;
        if (frame_size_u64 + FRAME_HEADER_SIZE > 0x7FFFFFFFULL - size_u64) {
            return NULL;
        }
        size_u64 += frame_size_u64 + FRAME_HEADER_SIZE;
        ALIGN_SIZE(size_u64, 32ULL);
    }
    if (size_u64 > 0x7FFFFFFFULL) {
        return NULL;
    }
    const DWORD size = (DWORD)size_u64;

    PSECURITY_DESCRIPTOR pSD = NULL;
    SECURITY_ATTRIBUTES sa;
    memset(&sa, 0, sizeof(sa));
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
    const DWORD create_err = GetLastError();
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
    if (!query_mapped_region(vq.header, (size_t)size, &vq.mapped_bytes)) {
        UnmapViewOfFile(vq.header);
        CloseHandle(vq.handle);
        return NULL;
    }

    /* Publish STARTING before rewriting layout fields when reusing an existing section. */
    shm_store_release_u32(&vq.header->state, SHARED_QUEUE_STATE_STARTING);
    vq.header->write_idx = 0;
    vq.header->read_idx = 0;
    for (size_t i = 0; i < 3; i++) {
        vq.header->offsets[i] = offset_frame[i];
        vq.validated_offsets[i] = offset_frame[i];
        vq.ts[i] = (uint64_t *)(((uint8_t *)vq.header) + offset_frame[i]);
        vq.frame[i] = ((uint8_t *)vq.header) + offset_frame[i] + FRAME_HEADER_SIZE;
    }
    vq.header->type = SHARED_QUEUE_TYPE_VIDEO;
    vq.header->cx = cx;
    vq.header->cy = cy;
    vq.header->interval = interval;
    for (size_t i = 0; i < 8; i++) {
        vq.header->reserved[i] = 0;
    }
    MemoryBarrier();

    vq.validated_cx = cx;
    vq.validated_cy = cy;
    vq.validated_interval = interval;
    vq.is_writer = true;
    vq.can_write_heartbeat = false;

    struct video_queue *pvq = (struct video_queue *)malloc(sizeof(vq));
    if (!pvq) {
        shm_store_release_u32(&vq.header->state, SHARED_QUEUE_STATE_STOPPING);
        UnmapViewOfFile(vq.header);
        CloseHandle(vq.handle);
        return NULL;
    }
    memcpy(pvq, &vq, sizeof(vq));
    return pvq;
}

video_queue_t *video_queue_open(void)
{
    struct video_queue vq;
    memset(&vq, 0, sizeof(vq));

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

    if (!query_mapped_region(vq.header, sizeof(struct queue_header), &vq.mapped_bytes)) {
        UnmapViewOfFile(vq.header);
        CloseHandle(vq.handle);
        return NULL;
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
    if (vq->header) {
        if (vq->is_writer) {
            shm_store_release_u32(&vq->header->state, SHARED_QUEUE_STATE_STOPPING);
        }
        UnmapViewOfFile(vq->header);
        vq->header = NULL;
    }
    if (vq->handle) {
        CloseHandle(vq->handle);
        vq->handle = NULL;
    }
    free(vq);
}

static bool video_queue_header_matches_cache(const struct video_queue *vq)
{
    if (!vq || !vq->header || !vq->ready_to_read) {
        return false;
    }
    const struct queue_header *qh = vq->header;
    if (shm_load_plain_u32(&qh->type) != SHARED_QUEUE_TYPE_VIDEO) {
        return false;
    }
    if (shm_load_plain_u32(&qh->cx) != vq->validated_cx ||
        shm_load_plain_u32(&qh->cy) != vq->validated_cy) {
        return false;
    }
    for (size_t i = 0; i < 3; i++) {
        if (shm_load_plain_u32(&qh->offsets[i]) != vq->validated_offsets[i]) {
            return false;
        }
    }
    return true;
}

static bool video_queue_validate_and_cache(struct video_queue *vq)
{
    if (!vq || !vq->header || vq->mapped_bytes < sizeof(struct queue_header)) {
        return false;
    }

    /* Single-fetch snapshot from untrusted shared memory to prevent TOCTOU double-fetch bugs. */
    const struct queue_header *qh = vq->header;
    const uint32_t qtype = shm_load_plain_u32(&qh->type);
    const uint32_t cx = shm_load_plain_u32(&qh->cx);
    const uint32_t cy = shm_load_plain_u32(&qh->cy);
    const uint64_t interval = shm_load_plain_u64(&qh->interval);
    uint32_t offsets[3];
    for (size_t i = 0; i < 3; i++) {
        offsets[i] = shm_load_plain_u32(&qh->offsets[i]);
    }
    MemoryBarrier();

    if (qtype != SHARED_QUEUE_TYPE_VIDEO) {
        vq->ready_to_read = false;
        return false;
    }

    uint64_t frame_size = 0;
    if (!compute_nv12_frame_size(cx, cy, &frame_size)) {
        vq->ready_to_read = false;
        return false;
    }

    const uint64_t slot_bytes = (uint64_t)FRAME_HEADER_SIZE + frame_size;
    const uint64_t mapped = (uint64_t)vq->mapped_bytes;
    for (size_t i = 0; i < 3; i++) {
        const uint64_t off = (uint64_t)offsets[i];
        if (off < sizeof(struct queue_header)) {
            vq->ready_to_read = false;
            return false;
        }
        if (off > mapped || slot_bytes > mapped - off || off > (uint64_t)SIZE_MAX) {
            vq->ready_to_read = false;
            return false;
        }
    }

    const bool layout_changed =
        !vq->ready_to_read ||
        vq->validated_cx != cx ||
        vq->validated_cy != cy ||
        vq->validated_offsets[0] != offsets[0] ||
        vq->validated_offsets[1] != offsets[1] ||
        vq->validated_offsets[2] != offsets[2];

    for (size_t i = 0; i < 3; i++) {
        const size_t off = (size_t)offsets[i];
        vq->validated_offsets[i] = offsets[i];
        vq->ts[i] = (uint64_t *)(((uint8_t *)vq->header) + off);
        vq->frame[i] = ((uint8_t *)vq->header) + off + FRAME_HEADER_SIZE;
    }
    vq->validated_cx = cx;
    vq->validated_cy = cy;
    vq->validated_interval = interval;
    vq->ready_to_read = true;
    if (layout_changed) {
        vq->has_last_inc = false;
        vq->dup_counter = 0;
    }
    return true;
}

void video_queue_get_info(video_queue_t *vq, uint32_t *cx, uint32_t *cy, uint64_t *interval)
{
    if (cx) {
        *cx = 0;
    }
    if (cy) {
        *cy = 0;
    }
    if (interval) {
        *interval = 0;
    }
    if (!vq || !vq->header) {
        return;
    }

    if (vq->is_writer) {
        if (cx) *cx = vq->validated_cx;
        if (cy) *cy = vq->validated_cy;
        if (interval) *interval = vq->validated_interval;
        return;
    }

    if (!vq->ready_to_read || !video_queue_header_matches_cache(vq)) {
        if (video_queue_state(vq) != SHARED_QUEUE_STATE_READY) {
            return;
        }
    }

    if (cx) *cx = vq->validated_cx;
    if (cy) *cy = vq->validated_cy;
    if (interval) *interval = vq->validated_interval;
}

void video_queue_touch_heartbeat(video_queue_t *vq)
{
    if (vq && vq->header && vq->can_write_heartbeat) {
        InterlockedIncrement((volatile LONG *)&vq->header->reserved[0]);
    }
}

void video_queue_write(video_queue_t *vq, uint8_t **data, uint32_t *linesize, uint64_t timestamp)
{
    if (!vq || !vq->header || !vq->is_writer || !data || !data[0] || !data[1] || !linesize) {
        return;
    }

    const uint32_t cx = vq->validated_cx;
    const uint32_t cy = vq->validated_cy;
    if (!dims_are_valid(cx, cy) || linesize[0] < cx || linesize[1] < cx) {
        return;
    }

    struct queue_header *qh = vq->header;
    const uint32_t inc = (uint32_t)InterlockedIncrement((volatile LONG *)&qh->write_idx);
    const size_t idx = (size_t)(inc % 3u);

    uint8_t *dst_y = vq->frame[idx];
    uint8_t *dst_uv = dst_y + (size_t)cx * (size_t)cy;

    memcpy(vq->ts[idx], &timestamp, sizeof(timestamp));
    if (linesize[0] == cx) {
        memcpy(dst_y, data[0], (size_t)cx * (size_t)cy);
    } else {
        for (uint32_t y = 0; y < cy; y++) {
            memcpy(dst_y + (size_t)y * cx, data[0] + (size_t)y * linesize[0], cx);
        }
    }

    const uint32_t uv_h = cy / 2u;
    if (linesize[1] == cx) {
        memcpy(dst_uv, data[1], (size_t)cx * (size_t)uv_h);
    } else {
        for (uint32_t y = 0; y < uv_h; y++) {
            memcpy(dst_uv + (size_t)y * cx, data[1] + (size_t)y * linesize[1], cx);
        }
    }

    shm_store_release_u32(&qh->read_idx, inc);
    shm_store_release_u32(&qh->state, SHARED_QUEUE_STATE_READY);
}

enum queue_state video_queue_state(video_queue_t *vq)
{
    if (!vq || !vq->header) {
        return SHARED_QUEUE_STATE_INVALID;
    }

    const uint32_t raw_state = shm_load_acquire_u32(&vq->header->state);
    if (raw_state > (uint32_t)SHARED_QUEUE_STATE_STOPPING) {
        vq->ready_to_read = false;
        return SHARED_QUEUE_STATE_INVALID;
    }

    const enum queue_state state = (enum queue_state)raw_state;
    if (state != SHARED_QUEUE_STATE_READY) {
        vq->ready_to_read = false;
        return state;
    }

    if (!vq->ready_to_read || !video_queue_header_matches_cache(vq)) {
        if (!video_queue_validate_and_cache(vq)) {
            return SHARED_QUEUE_STATE_INVALID;
        }
    }

    return SHARED_QUEUE_STATE_READY;
}

bool video_queue_read(video_queue_t *vq, nv12_scale_t *scale, void *dst, uint64_t *ts)
{
    if (!vq || !vq->header || !vq->ready_to_read || !scale || !dst || !ts) {
        return false;
    }

    struct queue_header *qh = vq->header;
    if (shm_load_acquire_u32(&qh->state) != (uint32_t)SHARED_QUEUE_STATE_READY) {
        vq->ready_to_read = false;
        return false;
    }

    if (!video_queue_header_matches_cache(vq)) {
        vq->ready_to_read = false;
        return false;
    }

    /* Reject stale/mismatched scaler geometry so nv12_do_scale can never read past mapped slot. */
    if (scale->src_cx != (int)vq->validated_cx || scale->src_cy != (int)vq->validated_cy) {
        return false;
    }
    if (scale->dst_cx < 2 || scale->dst_cy < 2 ||
        scale->dst_cx > (int)MAX_QUEUE_DIM || scale->dst_cy > (int)MAX_QUEUE_DIM ||
        (scale->dst_cx & 1) != 0 || (scale->dst_cy & 1) != 0) {
        return false;
    }

    const uint32_t inc = shm_load_acquire_u32(&qh->read_idx);
    video_queue_touch_heartbeat(vq);

    if (vq->has_last_inc && inc == vq->last_inc) {
        if (vq->dup_counter < MAX_DUP_FRAMES) {
            vq->dup_counter++;
        }
        if (vq->dup_counter >= MAX_DUP_FRAMES) {
            return false;
        }
    } else {
        vq->dup_counter = 0;
        vq->last_inc = inc;
        vq->has_last_inc = true;
    }

    const size_t idx = (size_t)(inc % 3u);
    memcpy(ts, vq->ts[idx], sizeof(uint64_t));
    nv12_do_scale(scale, (uint8_t *)dst, vq->frame[idx]);
    return true;
}
