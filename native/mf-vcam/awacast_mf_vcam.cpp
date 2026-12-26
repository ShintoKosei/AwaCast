/*
 * AwaCast Windows 11 Media Foundation Virtual Camera (MFCreateVirtualCamera + NV12 SHM)
 * Copyright (C) 2026 ShintoKosei
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

#include <windows.h>
#include <mfapi.h>
#include <mferror.h>
#include <mfidl.h>
#include <mfobjects.h>
#include <ks.h>
#include <ksmedia.h>
#include <ksproxy.h>
#include <strsafe.h>

#if __has_include(<mfvirtualcamera.h>)
#include <mfvirtualcamera.h>
#define AWACAST_HAS_MFVCAM_HEADER 1
#else
#define AWACAST_HAS_MFVCAM_HEADER 0
#endif

#include <atomic>
#include <climits>
#include <cstdint>
#include <cstring>
#include <new>
#include <string>
#include <utility>
#include <vector>

#include "vcam_raii.hpp"
#include "shared-memory-queue.h"
#include "sleepto.h"
#include "tiny-nv12-scale.h"

using awacast::ComPtr;
using awacast::CritSec;
using awacast::GetCurrentModulePath;
using awacast::ScopedCritSec;
using awacast::ScopedHModule;
using awacast::ScopedRegKey;
using awacast::ScopedSrwLock;
using awacast::ScopedVideoQueue;

// Freshly generated AwaCast Media Foundation Virtual Camera Activator CLSID
// {9A3C48E1-7D24-4F92-B6E5-3F1A84C29D70}
static const GUID CLSID_AwaCastMFVirtualCam = {
    0x9a3c48e1, 0x7d24, 0x4f92, {0xb6, 0xe5, 0x3f, 0x1a, 0x84, 0xc2, 0x9d, 0x70}};
static constexpr wchar_t kClsidStr[] = L"{9A3C48E1-7D24-4F92-B6E5-3F1A84C29D70}";
static constexpr wchar_t kFriendlyName[] = L"AwaCast Virtual Camera";

static constexpr uint32_t kMinVideoDim = 16u;
static constexpr uint32_t kMaxVideoDim = 16384u;
static constexpr uint64_t kDefaultInterval100ns = 333333ULL;  // ~30 fps
static constexpr uint64_t kMinInterval100ns = 41666ULL;       // ~240 fps
static constexpr uint64_t kMaxInterval100ns = 10000000ULL;    // 1 fps
static constexpr uint64_t kReopenThrottle100ns = 1500000ULL;  // 150 ms
static constexpr uint32_t kMaxStaleReadsBeforeReopen = 90u;

static HINSTANCE g_hInstance = nullptr;
static std::atomic<long> g_dllLocks{0};

#if !AWACAST_HAS_MFVCAM_HEADER
enum MFVirtualCameraType {
    MFVirtualCameraType_SoftwareCameraSource = 0,
};
enum MFVirtualCameraLifetime {
    MFVirtualCameraLifetime_Session = 0,
    MFVirtualCameraLifetime_System = 1,
};
enum MFVirtualCameraAccess {
    MFVirtualCameraAccess_CurrentUser = 0,
    MFVirtualCameraAccess_AllUsers = 1,
};
MIDL_INTERFACE("1C08A864-EF6C-4C75-AF59-5F2D68DA9563")
IMFVirtualCamera : public IMFAttributes {
public:
    virtual HRESULT STDMETHODCALLTYPE AddDeviceSourceInfo(LPCWSTR DeviceSourceInfo) = 0;
    virtual HRESULT STDMETHODCALLTYPE AddProperty(const DEVPROPKEY *pKey, DEVPROPTYPE Type,
                                                  const BYTE *pbData, ULONG cbData) = 0;
    virtual HRESULT STDMETHODCALLTYPE AddRegistryEntry(LPCWSTR EntryName, LPCWSTR SubkeyPath,
                                                       DWORD dwRegType, const BYTE *pbData,
                                                       ULONG cbData) = 0;
    virtual HRESULT STDMETHODCALLTYPE Start(IMFAsyncCallback *pCallback) = 0;
    virtual HRESULT STDMETHODCALLTYPE Stop(void) = 0;
    virtual HRESULT STDMETHODCALLTYPE Remove(void) = 0;
    virtual HRESULT STDMETHODCALLTYPE GetMediaSource(IMFMediaSource **ppMediaSource) = 0;
    virtual HRESULT STDMETHODCALLTYPE SendCameraProperty(REFGUID propertySet, ULONG propertyId,
                                                         ULONG propertyFlags, void *propertyPayload,
                                                         ULONG propertyPayloadLength, void *data,
                                                         ULONG dataLength,
                                                         ULONG *dataWritten) = 0;
    virtual HRESULT STDMETHODCALLTYPE CreateSyncEvent(REFGUID kseventSet, ULONG kseventId,
                                                      ULONG kseventFlags, HANDLE eventHandle,
                                                      IMFCameraSyncObject **cameraSyncObject) = 0;
    virtual HRESULT STDMETHODCALLTYPE CreateSyncSemaphore(
        REFGUID kseventSet, ULONG kseventId, ULONG kseventFlags, HANDLE semaphoreHandle,
        LONG semaphoreAdjustment, IMFCameraSyncObject **cameraSyncObject) = 0;
    virtual HRESULT STDMETHODCALLTYPE Shutdown(void) = 0;
};
#endif

typedef HRESULT(WINAPI *PFN_MFCreateVirtualCamera)(
    MFVirtualCameraType type, MFVirtualCameraLifetime lifetime, MFVirtualCameraAccess access,
    LPCWSTR friendlyName, LPCWSTR sourceId, const GUID *categories, ULONG categoryCount,
    IMFVirtualCamera **virtualCamera);

typedef LONG(WINAPI *PFN_RtlGetVersion)(PRTL_OSVERSIONINFOW);

static bool VideoDimsValid(uint32_t w, uint32_t h) noexcept {
    return w >= kMinVideoDim && h >= kMinVideoDim && w <= kMaxVideoDim && h <= kMaxVideoDim &&
           (w & 1u) == 0u && (h & 1u) == 0u;
}

static bool ComputeNv12SampleBytes(uint32_t w, uint32_t h, DWORD *out_bytes) noexcept {
    if (!out_bytes || !VideoDimsValid(w, h)) return false;
    const uint64_t pixels = static_cast<uint64_t>(w) * static_cast<uint64_t>(h);
    const uint64_t bytes = pixels + (pixels / 2ULL);
    if (bytes == 0 || bytes > MAXDWORD) return false;
    *out_bytes = static_cast<DWORD>(bytes);
    return true;
}

static uint64_t ComputeFrameInterval100ns(uint32_t fps_num, uint32_t fps_den) noexcept {
    if (fps_num == 0 || fps_den == 0) return kDefaultInterval100ns;
    const uint64_t iv = (10000000ULL * static_cast<uint64_t>(fps_den)) / static_cast<uint64_t>(fps_num);
    if (iv < kMinInterval100ns) return kMinInterval100ns;
    if (iv > kMaxInterval100ns) return kMaxInterval100ns;
    return iv;
}

static bool IsWindows11OrGreater() noexcept {
    HMODULE ntdll = GetModuleHandleW(L"ntdll.dll");
    if (!ntdll) return false;
    auto fn = reinterpret_cast<PFN_RtlGetVersion>(GetProcAddress(ntdll, "RtlGetVersion"));
    if (!fn) return false;
    RTL_OSVERSIONINFOW rovi{};
    rovi.dwOSVersionInfoSize = sizeof(rovi);
    if (fn(&rovi) != 0) return false;
    return (rovi.dwMajorVersion > 10) ||
           (rovi.dwMajorVersion == 10 && rovi.dwBuildNumber >= 22000);
}

static HRESULT CreateNv12MediaType(uint32_t w, uint32_t h, uint32_t fps_num, uint32_t fps_den,
                                   IMFMediaType **out) noexcept {
    if (!out) return E_POINTER;
    *out = nullptr;
    DWORD sample_bytes = 0;
    if (!ComputeNv12SampleBytes(w, h, &sample_bytes) || fps_num == 0 || fps_den == 0) {
        return E_INVALIDARG;
    }

    ComPtr<IMFMediaType> mt;
    HRESULT hr = MFCreateMediaType(mt.Put());
    if (FAILED(hr)) return hr;
    hr = mt->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
    if (FAILED(hr)) return hr;
    hr = mt->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_NV12);
    if (FAILED(hr)) return hr;
    hr = mt->SetUINT32(MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
    if (FAILED(hr)) return hr;
    hr = mt->SetUINT32(MF_MT_ALL_SAMPLES_INDEPENDENT, TRUE);
    if (FAILED(hr)) return hr;
    hr = MFSetAttributeSize(mt.Get(), MF_MT_FRAME_SIZE, w, h);
    if (FAILED(hr)) return hr;
    hr = MFSetAttributeRatio(mt.Get(), MF_MT_FRAME_RATE, fps_num, fps_den);
    if (FAILED(hr)) return hr;
    hr = MFSetAttributeRatio(mt.Get(), MF_MT_PIXEL_ASPECT_RATIO, 1, 1);
    if (FAILED(hr)) return hr;
    hr = mt->SetUINT32(MF_MT_DEFAULT_STRIDE, w);
    if (FAILED(hr)) return hr;
    hr = mt->SetUINT32(MF_MT_SAMPLE_SIZE, sample_bytes);
    if (FAILED(hr)) return hr;

    *out = mt.Detach();
    return S_OK;
}

static void FillNv12Standby(uint8_t *dst, uint32_t w, uint32_t h) noexcept {
    if (!dst || !VideoDimsValid(w, h)) return;
    const size_t y_size = static_cast<size_t>(w) * static_cast<size_t>(h);
    std::memset(dst, 16, y_size);
    std::memset(dst + y_size, 128, y_size / 2);
}

class ScopedBufferLock {
public:
    ScopedBufferLock() noexcept = default;
    ~ScopedBufferLock() noexcept { Unlock(); }

    ScopedBufferLock(const ScopedBufferLock &) = delete;
    ScopedBufferLock &operator=(const ScopedBufferLock &) = delete;

    HRESULT Lock(IMFMediaBuffer *buffer, BYTE **out_ptr, DWORD *out_max_len) noexcept {
        if (!buffer || !out_ptr) return E_POINTER;
        Unlock();
        HRESULT hr = buffer->Lock(out_ptr, out_max_len, nullptr);
        if (SUCCEEDED(hr)) {
            buffer_ = buffer;
        }
        return hr;
    }

    void Unlock() noexcept {
        if (buffer_) {
            IMFMediaBuffer *b = buffer_;
            buffer_ = nullptr;
            b->Unlock();
        }
    }

private:
    IMFMediaBuffer *buffer_ = nullptr;
};

class AwaCastMFSource;

class AwaCastMFStream final : public IMFMediaStream2 {
public:
    static HRESULT CreateInstance(AwaCastMFSource *source, IMFStreamDescriptor *sd,
                                  ComPtr<AwaCastMFStream> *out) {
        if (!source || !sd || !out) return E_POINTER;
        out->Reset();
        auto *raw = new (std::nothrow) AwaCastMFStream(source, sd);
        if (!raw) return E_OUTOFMEMORY;
        ComPtr<AwaCastMFStream> stream = ComPtr<AwaCastMFStream>::Attach(raw);
        HRESULT hr = stream->Initialize();
        if (FAILED(hr)) return hr;
        *out = std::move(stream);
        return S_OK;
    }

    ~AwaCastMFStream() {
        Shutdown();
        g_dllLocks.fetch_sub(1, std::memory_order_acq_rel);
    }

    void DetachSource() noexcept {
        ScopedCritSec lk(cs_);
        source_ = nullptr;
    }

    HRESULT ApplyMediaType(IMFMediaType *mt) noexcept {
        if (!mt) return E_POINTER;
        GUID major = GUID_NULL;
        GUID sub = GUID_NULL;
        UINT32 w = 0;
        UINT32 h = 0;
        if (FAILED(mt->GetGUID(MF_MT_MAJOR_TYPE, &major)) || major != MFMediaType_Video) {
            return MF_E_INVALIDMEDIATYPE;
        }
        if (FAILED(mt->GetGUID(MF_MT_SUBTYPE, &sub)) || sub != MFVideoFormat_NV12) {
            return MF_E_INVALIDMEDIATYPE;
        }
        if (FAILED(MFGetAttributeSize(mt, MF_MT_FRAME_SIZE, &w, &h)) || !VideoDimsValid(w, h)) {
            return MF_E_INVALIDMEDIATYPE;
        }

        ComPtr<IMFStreamDescriptor> sd;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_ || !sd_) return MF_E_SHUTDOWN;
            sd = sd_;
        }
        ComPtr<IMFMediaTypeHandler> handler;
        HRESULT hr = sd->GetMediaTypeHandler(handler.Put());
        if (FAILED(hr) || !handler) return FAILED(hr) ? hr : E_FAIL;
        return handler->SetCurrentMediaType(mt);
    }

    HRESULT Start(const PROPVARIANT *pos) {
        ComPtr<IMFMediaEventQueue> ev;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_ || !events_) return MF_E_SHUTDOWN;
            running_ = true;
            stream_state_ = MF_STREAM_STATE_RUNNING;
            ev = events_;
        }
        {
            ScopedCritSec vq_lk(vq_cs_);
            if (!vq_) {
                vq_.Reset(video_queue_open());
                stale_reads_ = 0;
                last_open_attempt_100ns_ = gettime_100ns();
            }
        }
        PROPVARIANT empty;
        PropVariantInit(&empty);
        return ev->QueueEventParamVar(MEStreamStarted, GUID_NULL, S_OK, pos ? pos : &empty);
    }

    HRESULT Stop() {
        ComPtr<IMFMediaEventQueue> ev;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_ || !events_) return MF_E_SHUTDOWN;
            running_ = false;
            stream_state_ = MF_STREAM_STATE_STOPPED;
            ev = events_;
        }
        {
            ScopedCritSec vq_lk(vq_cs_);
            vq_.Reset();
            stale_reads_ = 0;
            last_open_attempt_100ns_ = 0;
        }
        return ev->QueueEventParamVar(MEStreamStopped, GUID_NULL, S_OK, nullptr);
    }

    HRESULT Shutdown() {
        ComPtr<IMFMediaEventQueue> ev;
        ComPtr<IMFStreamDescriptor> sd;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_) return S_OK;
            shutdown_ = true;
            running_ = false;
            stream_state_ = MF_STREAM_STATE_STOPPED;
            source_ = nullptr;
            ev.Swap(events_);
            sd.Swap(sd_);
        }
        {
            ScopedCritSec vq_lk(vq_cs_);
            vq_.Reset();
            stale_reads_ = 0;
            last_open_attempt_100ns_ = 0;
        }
        if (ev) {
            ev->Shutdown();
        }
        return S_OK;
    }

    // IUnknown
    STDMETHODIMP QueryInterface(REFIID riid, void **ppv) override {
        if (!ppv) return E_POINTER;
        if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IMFMediaEventGenerator) ||
            IsEqualIID(riid, IID_IMFMediaStream) || IsEqualIID(riid, IID_IMFMediaStream2)) {
            *ppv = static_cast<IMFMediaStream2 *>(this);
            AddRef();
            return S_OK;
        }
        *ppv = nullptr;
        return E_NOINTERFACE;
    }
    STDMETHODIMP_(ULONG) AddRef() override {
        return static_cast<ULONG>(ref_.fetch_add(1, std::memory_order_relaxed) + 1);
    }
    STDMETHODIMP_(ULONG) Release() override {
        ULONG r = static_cast<ULONG>(ref_.fetch_sub(1, std::memory_order_acq_rel) - 1);
        if (r == 0) delete this;
        return r;
    }

    // IMFMediaEventGenerator (never hold cs_ across blocking GetEvent or callback-firing QueueEvent)
    STDMETHODIMP GetEvent(DWORD dwFlags, IMFMediaEvent **ppEvent) override {
        ComPtr<IMFMediaEventQueue> ev;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_ || !events_) return MF_E_SHUTDOWN;
            ev = events_;
        }
        return ev->GetEvent(dwFlags, ppEvent);
    }
    STDMETHODIMP BeginGetEvent(IMFAsyncCallback *pCallback, IUnknown *punkState) override {
        ComPtr<IMFMediaEventQueue> ev;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_ || !events_) return MF_E_SHUTDOWN;
            ev = events_;
        }
        return ev->BeginGetEvent(pCallback, punkState);
    }
    STDMETHODIMP EndGetEvent(IMFAsyncResult *pResult, IMFMediaEvent **ppEvent) override {
        ComPtr<IMFMediaEventQueue> ev;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_ || !events_) return MF_E_SHUTDOWN;
            ev = events_;
        }
        return ev->EndGetEvent(pResult, ppEvent);
    }
    STDMETHODIMP QueueEvent(MediaEventType met, REFGUID guidExtendedType, HRESULT hrStatus,
                            const PROPVARIANT *pvValue) override {
        ComPtr<IMFMediaEventQueue> ev;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_ || !events_) return MF_E_SHUTDOWN;
            ev = events_;
        }
        return ev->QueueEventParamVar(met, guidExtendedType, hrStatus, pvValue);
    }

    // IMFMediaStream
    STDMETHODIMP GetMediaSource(IMFMediaSource **ppMediaSource) override;
    STDMETHODIMP GetStreamDescriptor(IMFStreamDescriptor **ppStreamDescriptor) override {
        if (!ppStreamDescriptor) return E_POINTER;
        *ppStreamDescriptor = nullptr;
        ScopedCritSec lk(cs_);
        if (shutdown_ || !sd_) return MF_E_SHUTDOWN;
        return sd_.CopyTo(ppStreamDescriptor);
    }

    // IMFMediaStream2
    STDMETHODIMP SetStreamState(MF_STREAM_STATE value) override {
        if (value != MF_STREAM_STATE_STOPPED && value != MF_STREAM_STATE_PAUSED &&
            value != MF_STREAM_STATE_RUNNING) {
            return E_INVALIDARG;
        }
        ComPtr<IMFMediaEventQueue> ev;
        MediaEventType met = MEStreamStopped;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_ || !events_) return MF_E_SHUTDOWN;
            if (stream_state_ == value) return S_OK;
            stream_state_ = value;
            running_ = (value == MF_STREAM_STATE_RUNNING);
            ev = events_;
        }
        if (value == MF_STREAM_STATE_STOPPED) {
            ScopedCritSec vq_lk(vq_cs_);
            vq_.Reset();
            stale_reads_ = 0;
            last_open_attempt_100ns_ = 0;
            met = MEStreamStopped;
        } else if (value == MF_STREAM_STATE_PAUSED) {
            met = MEStreamPaused;
        } else {
            met = MEStreamStarted;
        }
        PROPVARIANT empty;
        PropVariantInit(&empty);
        return ev->QueueEventParamVar(met, GUID_NULL, S_OK,
                                      (met == MEStreamStarted) ? &empty : nullptr);
    }
    STDMETHODIMP GetStreamState(MF_STREAM_STATE *value) override {
        if (!value) return E_POINTER;
        ScopedCritSec lk(cs_);
        if (shutdown_) return MF_E_SHUTDOWN;
        *value = stream_state_;
        return S_OK;
    }

    STDMETHODIMP RequestSample(IUnknown *pToken) override {
        ComPtr<IMFStreamDescriptor> sd;
        ComPtr<IMFMediaEventQueue> ev;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_ || !events_ || !sd_) return MF_E_SHUTDOWN;
            if (!running_) return MF_E_MEDIA_SOURCE_WRONGSTATE;
            sd = sd_;
            ev = events_;
        }

        uint32_t dst_w = 1280;
        uint32_t dst_h = 720;
        uint32_t fps_num = 30;
        uint32_t fps_den = 1;
        ComPtr<IMFMediaTypeHandler> handler;
        if (SUCCEEDED(sd->GetMediaTypeHandler(handler.Put())) && handler) {
            ComPtr<IMFMediaType> cur;
            if (SUCCEEDED(handler->GetCurrentMediaType(cur.Put())) && cur) {
                UINT32 w = 0;
                UINT32 h = 0;
                if (SUCCEEDED(MFGetAttributeSize(cur.Get(), MF_MT_FRAME_SIZE, &w, &h)) &&
                    VideoDimsValid(w, h)) {
                    dst_w = w;
                    dst_h = h;
                }
                UINT32 fn = 0;
                UINT32 fd = 0;
                if (SUCCEEDED(MFGetAttributeRatio(cur.Get(), MF_MT_FRAME_RATE, &fn, &fd)) &&
                    fn > 0 && fd > 0) {
                    fps_num = fn;
                    fps_den = fd;
                }
            }
        }

        DWORD byte_len = 0;
        if (!ComputeNv12SampleBytes(dst_w, dst_h, &byte_len)) {
            return E_UNEXPECTED;
        }
        const uint64_t interval = ComputeFrameInterval100ns(fps_num, fps_den);

        ComPtr<IMFSample> sample;
        HRESULT hr = MFCreateSample(sample.Put());
        if (FAILED(hr) || !sample) return FAILED(hr) ? hr : E_OUTOFMEMORY;

        ComPtr<IMFMediaBuffer> buffer;
        hr = MFCreateMemoryBuffer(byte_len, buffer.Put());
        if (FAILED(hr) || !buffer) return FAILED(hr) ? hr : E_OUTOFMEMORY;

        {
            ScopedBufferLock buf_lock;
            BYTE *dst = nullptr;
            DWORD max_len = 0;
            hr = buf_lock.Lock(buffer.Get(), &dst, &max_len);
            if (FAILED(hr) || !dst || max_len < byte_len) {
                return FAILED(hr) ? hr : E_UNEXPECTED;
            }

            bool got_frame = false;
            {
                ScopedCritSec vq_lk(vq_cs_);
                if (!vq_) {
                    const uint64_t now = gettime_100ns();
                    if (last_open_attempt_100ns_ == 0 ||
                        now >= last_open_attempt_100ns_ + kReopenThrottle100ns) {
                        last_open_attempt_100ns_ = now;
                        vq_.Reset(video_queue_open());
                        stale_reads_ = 0;
                    }
                }
                if (vq_) {
                    const enum queue_state st = video_queue_state(vq_.Get());
                    if (st == SHARED_QUEUE_STATE_STOPPING || st == SHARED_QUEUE_STATE_INVALID) {
                        vq_.Reset();
                        stale_reads_ = 0;
                    } else if (st == SHARED_QUEUE_STATE_STARTING) {
                        if (++stale_reads_ >= kMaxStaleReadsBeforeReopen) {
                            vq_.Reset();
                            stale_reads_ = 0;
                        }
                    } else if (st == SHARED_QUEUE_STATE_READY) {
                        uint32_t src_cx = 0;
                        uint32_t src_cy = 0;
                        uint64_t q_iv = 0;
                        video_queue_get_info(vq_.Get(), &src_cx, &src_cy, &q_iv);
                        if (VideoDimsValid(src_cx, src_cy)) {
                            nv12_scale_t sc{};
                            nv12_scale_init(&sc, TARGET_FORMAT_NV12, static_cast<int>(dst_w),
                                            static_cast<int>(dst_h), static_cast<int>(src_cx),
                                            static_cast<int>(src_cy));
                            uint64_t ts = 0;
                            if (video_queue_read(vq_.Get(), &sc, dst, &ts)) {
                                got_frame = true;
                                stale_reads_ = 0;
                            } else if (++stale_reads_ >= kMaxStaleReadsBeforeReopen) {
                                // Release orphaned SHM handle if writer died abruptly.
                                vq_.Reset();
                                stale_reads_ = 0;
                            }
                        } else {
                            vq_.Reset();
                            stale_reads_ = 0;
                        }
                    }
                }
            }

            if (!got_frame) {
                FillNv12Standby(dst, dst_w, dst_h);
            }
            buf_lock.Unlock();
        }

        hr = buffer->SetCurrentLength(byte_len);
        if (FAILED(hr)) return hr;
        hr = sample->AddBuffer(buffer.Get());
        if (FAILED(hr)) return hr;
        hr = sample->SetSampleTime(static_cast<LONGLONG>(gettime_100ns()));
        if (FAILED(hr)) return hr;
        hr = sample->SetSampleDuration(static_cast<LONGLONG>(interval));
        if (FAILED(hr)) return hr;
        if (pToken) {
            hr = sample->SetUnknown(MFSampleExtension_Token, pToken);
            if (FAILED(hr)) return hr;
        }

        // Check shutdown once more before queueing, then release lock prior to QueueEventParamUnk.
        {
            ScopedCritSec lk(cs_);
            if (shutdown_) return MF_E_SHUTDOWN;
            if (!running_) return MF_E_MEDIA_SOURCE_WRONGSTATE;
        }
        return ev->QueueEventParamUnk(MEMediaSample, GUID_NULL, S_OK, sample.Get());
    }

private:
    AwaCastMFStream(AwaCastMFSource *source, IMFStreamDescriptor *sd)
        : ref_(1), source_(source), sd_(ComPtr<IMFStreamDescriptor>::CopyFrom(sd)) {
        g_dllLocks.fetch_add(1, std::memory_order_relaxed);
    }

    HRESULT Initialize() { return MFCreateEventQueue(events_.Put()); }

    std::atomic<long> ref_;
    CritSec cs_;
    CritSec vq_cs_;
    AwaCastMFSource *source_ = nullptr; // Weak back-pointer guarded by cs_ + source_->TryAddRef()
    ComPtr<IMFStreamDescriptor> sd_;
    ComPtr<IMFMediaEventQueue> events_;
    ScopedVideoQueue vq_;
    uint32_t stale_reads_ = 0;
    uint64_t last_open_attempt_100ns_ = 0;
    MF_STREAM_STATE stream_state_ = MF_STREAM_STATE_STOPPED;
    bool running_ = false;
    std::atomic<bool> shutdown_{false};
};

class AwaCastMFSource final : public IMFMediaSourceEx, public IMFGetService, public IKsControl {
public:
    static HRESULT CreateInstance(ComPtr<AwaCastMFSource> *out) {
        if (!out) return E_POINTER;
        out->Reset();
        auto *raw = new (std::nothrow) AwaCastMFSource();
        if (!raw) return E_OUTOFMEMORY;
        ComPtr<AwaCastMFSource> src = ComPtr<AwaCastMFSource>::Attach(raw);
        HRESULT hr = src->Initialize();
        if (FAILED(hr)) return hr;
        *out = std::move(src);
        return S_OK;
    }

    ~AwaCastMFSource() {
        ComPtr<AwaCastMFStream> st;
        {
            ScopedCritSec lk(cs_);
            st = stream_;
        }
        if (st) {
            st->DetachSource();
        }
        Shutdown();
        g_dllLocks.fetch_sub(1, std::memory_order_acq_rel);
    }

    bool TryAddRef() noexcept {
        long cur = ref_.load(std::memory_order_acquire);
        while (cur > 0) {
            if (ref_.compare_exchange_weak(cur, cur + 1, std::memory_order_acq_rel,
                                           std::memory_order_acquire)) {
                return true;
            }
        }
        return false;
    }

    bool IsShutdown() const noexcept { return shutdown_.load(std::memory_order_acquire); }

    // IUnknown
    STDMETHODIMP QueryInterface(REFIID riid, void **ppv) override {
        if (!ppv) return E_POINTER;
        if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IMFMediaEventGenerator) ||
            IsEqualIID(riid, IID_IMFMediaSource) || IsEqualIID(riid, IID_IMFMediaSourceEx)) {
            *ppv = static_cast<IMFMediaSourceEx *>(this);
            AddRef();
            return S_OK;
        }
        if (IsEqualIID(riid, IID_IMFGetService)) {
            *ppv = static_cast<IMFGetService *>(this);
            AddRef();
            return S_OK;
        }
        if (IsEqualIID(riid, __uuidof(IKsControl))) {
            *ppv = static_cast<IKsControl *>(this);
            AddRef();
            return S_OK;
        }
        *ppv = nullptr;
        return E_NOINTERFACE;
    }
    STDMETHODIMP_(ULONG) AddRef() override {
        return static_cast<ULONG>(ref_.fetch_add(1, std::memory_order_relaxed) + 1);
    }
    STDMETHODIMP_(ULONG) Release() override {
        ULONG r = static_cast<ULONG>(ref_.fetch_sub(1, std::memory_order_acq_rel) - 1);
        if (r == 0) delete this;
        return r;
    }

    // IMFMediaEventGenerator (never hold cs_ across event queue calls)
    STDMETHODIMP GetEvent(DWORD dwFlags, IMFMediaEvent **ppEvent) override {
        ComPtr<IMFMediaEventQueue> ev;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_ || !events_) return MF_E_SHUTDOWN;
            ev = events_;
        }
        return ev->GetEvent(dwFlags, ppEvent);
    }
    STDMETHODIMP BeginGetEvent(IMFAsyncCallback *pCallback, IUnknown *punkState) override {
        ComPtr<IMFMediaEventQueue> ev;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_ || !events_) return MF_E_SHUTDOWN;
            ev = events_;
        }
        return ev->BeginGetEvent(pCallback, punkState);
    }
    STDMETHODIMP EndGetEvent(IMFAsyncResult *pResult, IMFMediaEvent **ppEvent) override {
        ComPtr<IMFMediaEventQueue> ev;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_ || !events_) return MF_E_SHUTDOWN;
            ev = events_;
        }
        return ev->EndGetEvent(pResult, ppEvent);
    }
    STDMETHODIMP QueueEvent(MediaEventType met, REFGUID guidExtendedType, HRESULT hrStatus,
                            const PROPVARIANT *pvValue) override {
        ComPtr<IMFMediaEventQueue> ev;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_ || !events_) return MF_E_SHUTDOWN;
            ev = events_;
        }
        return ev->QueueEventParamVar(met, guidExtendedType, hrStatus, pvValue);
    }

    // IMFMediaSource
    STDMETHODIMP GetCharacteristics(DWORD *pdwCharacteristics) override {
        if (!pdwCharacteristics) return E_POINTER;
        ScopedCritSec lk(cs_);
        if (shutdown_) return MF_E_SHUTDOWN;
        *pdwCharacteristics = MFMEDIASOURCE_IS_LIVE;
        return S_OK;
    }
    STDMETHODIMP CreatePresentationDescriptor(IMFPresentationDescriptor **ppPD) override {
        if (!ppPD) return E_POINTER;
        *ppPD = nullptr;
        ComPtr<IMFPresentationDescriptor> pd;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_ || !pd_) return MF_E_SHUTDOWN;
            pd = pd_;
        }
        return pd->Clone(ppPD);
    }
    STDMETHODIMP Start(IMFPresentationDescriptor *pPD, const GUID *pguidTimeFormat,
                       const PROPVARIANT *pvarStartPosition) override {
        if (pguidTimeFormat && !IsEqualGUID(*pguidTimeFormat, GUID_NULL)) {
            return MF_E_UNSUPPORTED_TIME_FORMAT;
        }
        if (pvarStartPosition && pvarStartPosition->vt != VT_EMPTY &&
            pvarStartPosition->vt != VT_I8) {
            return MF_E_INVALIDREQUEST;
        }

        // Inspect caller's presentation descriptor outside lock to honor negotiated resolution/FPS.
        bool stream_selected = true;
        ComPtr<IMFMediaType> negotiated_mt;
        if (pPD) {
            BOOL selected = FALSE;
            ComPtr<IMFStreamDescriptor> caller_sd;
            if (SUCCEEDED(pPD->GetStreamDescriptorByIndex(0, &selected, caller_sd.Put()))) {
                stream_selected = (selected != FALSE);
                if (stream_selected && caller_sd) {
                    ComPtr<IMFMediaTypeHandler> handler;
                    if (SUCCEEDED(caller_sd->GetMediaTypeHandler(handler.Put())) && handler) {
                        handler->GetCurrentMediaType(negotiated_mt.Put());
                    }
                }
            }
        }

        ComPtr<IMFMediaEventQueue> ev;
        ComPtr<AwaCastMFStream> st;
        bool first_announce = false;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_ || !events_) return MF_E_SHUTDOWN;
            ev = events_;
            st = stream_;
            if (stream_selected && st) {
                first_announce = !stream_announced_;
                stream_announced_ = true;
            }
        }

        if (st) {
            if (stream_selected) {
                if (negotiated_mt) {
                    (void)st->ApplyMediaType(negotiated_mt.Get());
                }
                const MediaEventType stream_evt = first_announce ? MENewStream : MEUpdatedStream;
                HRESULT hr = ev->QueueEventParamUnk(stream_evt, GUID_NULL, S_OK, st.Get());
                if (FAILED(hr)) return hr;
                hr = st->Start(pvarStartPosition);
                if (FAILED(hr)) return hr;
            } else {
                (void)st->Stop();
            }
        }

        PROPVARIANT empty;
        PropVariantInit(&empty);
        return ev->QueueEventParamVar(MESourceStarted, GUID_NULL, S_OK,
                                      pvarStartPosition ? pvarStartPosition : &empty);
    }
    STDMETHODIMP Stop() override {
        ComPtr<IMFMediaEventQueue> ev;
        ComPtr<AwaCastMFStream> st;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_ || !events_) return MF_E_SHUTDOWN;
            ev = events_;
            st = stream_;
        }
        if (st) {
            (void)st->Stop();
        }
        return ev->QueueEventParamVar(MESourceStopped, GUID_NULL, S_OK, nullptr);
    }
    STDMETHODIMP Pause() override {
        ScopedCritSec lk(cs_);
        if (shutdown_) return MF_E_SHUTDOWN;
        return MF_E_INVALID_STATE_TRANSITION;
    }
    STDMETHODIMP Shutdown() override {
        ComPtr<IMFMediaEventQueue> ev;
        ComPtr<AwaCastMFStream> st;
        ComPtr<IMFPresentationDescriptor> pd;
        ComPtr<IMFAttributes> attrs;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_.load(std::memory_order_acquire)) return S_OK;
            shutdown_.store(true, std::memory_order_release);
            ev.Swap(events_);
            st.Swap(stream_);
            pd.Swap(pd_);
            attrs.Swap(attrs_);
        }
        if (st) {
            st->Shutdown();
        }
        if (ev) {
            ev->Shutdown();
        }
        return S_OK;
    }

    // IMFMediaSourceEx
    STDMETHODIMP GetSourceAttributes(IMFAttributes **ppAttributes) override {
        if (!ppAttributes) return E_POINTER;
        *ppAttributes = nullptr;
        ScopedCritSec lk(cs_);
        if (shutdown_ || !attrs_) return MF_E_SHUTDOWN;
        return attrs_.CopyTo(ppAttributes);
    }
    STDMETHODIMP GetStreamAttributes(DWORD dwStreamIdentifier,
                                     IMFAttributes **ppAttributes) override {
        if (!ppAttributes) return E_POINTER;
        *ppAttributes = nullptr;
        {
            ScopedCritSec lk(cs_);
            if (shutdown_) return MF_E_SHUTDOWN;
        }
        if (dwStreamIdentifier != 0) return MF_E_INVALIDSTREAMNUMBER;
        return MFCreateAttributes(ppAttributes, 0);
    }
    STDMETHODIMP SetD3DManager(IUnknown *) override {
        ScopedCritSec lk(cs_);
        if (shutdown_) return MF_E_SHUTDOWN;
        return S_OK;
    }

    // IMFGetService
    STDMETHODIMP GetService(REFGUID, REFIID riid, LPVOID *ppvObject) override {
        return QueryInterface(riid, ppvObject);
    }

    // IKsControl (no custom KS properties; return ERROR_SET_NOT_FOUND cleanly)
    STDMETHODIMP KsProperty(PKSPROPERTY, ULONG, LPVOID, ULONG, ULONG *BytesReturned) override {
        if (BytesReturned) *BytesReturned = 0;
        return HRESULT_FROM_WIN32(ERROR_SET_NOT_FOUND);
    }
    STDMETHODIMP KsMethod(PKSMETHOD, ULONG, LPVOID, ULONG, ULONG *BytesReturned) override {
        if (BytesReturned) *BytesReturned = 0;
        return HRESULT_FROM_WIN32(ERROR_SET_NOT_FOUND);
    }
    STDMETHODIMP KsEvent(PKSEVENT, ULONG, LPVOID, ULONG, ULONG *BytesReturned) override {
        if (BytesReturned) *BytesReturned = 0;
        return HRESULT_FROM_WIN32(ERROR_SET_NOT_FOUND);
    }

private:
    AwaCastMFSource() : ref_(1) { g_dllLocks.fetch_add(1, std::memory_order_relaxed); }

    HRESULT Initialize() {
        HRESULT hr = MFCreateEventQueue(events_.Put());
        if (FAILED(hr)) return hr;

        hr = MFCreateAttributes(attrs_.Put(), 4);
        if (FAILED(hr)) return hr;
        hr = attrs_->SetUINT32(MF_VIRTUALCAMERA_PROVIDE_ASSOCIATED_CAMERA_SOURCES, 0);
        if (FAILED(hr)) return hr;

        // Advertise common landscape + portrait resolutions so FrameServer / Camera App / Teams
        // can negotiate seamlessly, with current AwaCastVideoQueue resolution placed first.
        std::vector<std::pair<uint32_t, uint32_t>> modes = {
            {1920, 1080}, {1280, 720}, {1080, 1920}, {720, 1280}, {2560, 1440}, {640, 480}};
        {
            ScopedVideoQueue vq(video_queue_open());
            if (vq && video_queue_state(vq.Get()) == SHARED_QUEUE_STATE_READY) {
                uint32_t cx = 0;
                uint32_t cy = 0;
                uint64_t iv = 0;
                video_queue_get_info(vq.Get(), &cx, &cy, &iv);
                if (VideoDimsValid(cx, cy)) {
                    for (auto it = modes.begin(); it != modes.end();) {
                        if (it->first == cx && it->second == cy) {
                            it = modes.erase(it);
                        } else {
                            ++it;
                        }
                    }
                    modes.insert(modes.begin(), {cx, cy});
                }
            }
        }

        std::vector<ComPtr<IMFMediaType>> owned_types;
        std::vector<IMFMediaType *> raw_types;
        owned_types.reserve(modes.size());
        raw_types.reserve(modes.size());
        for (const auto &m : modes) {
            ComPtr<IMFMediaType> mt;
            if (SUCCEEDED(CreateNv12MediaType(m.first, m.second, 30, 1, mt.Put())) && mt) {
                raw_types.push_back(mt.Get());
                owned_types.push_back(std::move(mt));
            }
        }
        if (raw_types.empty()) return E_OUTOFMEMORY;

        ComPtr<IMFStreamDescriptor> sd;
        hr = MFCreateStreamDescriptor(0, static_cast<DWORD>(raw_types.size()), raw_types.data(),
                                      sd.Put());
        if (FAILED(hr) || !sd) return FAILED(hr) ? hr : E_FAIL;

        ComPtr<IMFMediaTypeHandler> handler;
        hr = sd->GetMediaTypeHandler(handler.Put());
        if (FAILED(hr) || !handler) return FAILED(hr) ? hr : E_FAIL;
        hr = handler->SetCurrentMediaType(raw_types[0]);
        if (FAILED(hr)) return hr;

        (void)sd->SetGUID(MF_SD_STREAM_NAME, PINNAME_VIDEO_CAPTURE);

        IMFStreamDescriptor *sd_ptr = sd.Get();
        hr = MFCreatePresentationDescriptor(1, &sd_ptr, pd_.Put());
        if (FAILED(hr) || !pd_) return FAILED(hr) ? hr : E_FAIL;
        hr = pd_->SelectStream(0);
        if (FAILED(hr)) return hr;

        hr = AwaCastMFStream::CreateInstance(this, sd.Get(), &stream_);
        return hr;
    }

    std::atomic<long> ref_;
    CritSec cs_;
    ComPtr<IMFMediaEventQueue> events_;
    ComPtr<IMFAttributes> attrs_;
    ComPtr<IMFPresentationDescriptor> pd_;
    ComPtr<AwaCastMFStream> stream_;
    bool stream_announced_ = false;
    std::atomic<bool> shutdown_{false};
};

STDMETHODIMP AwaCastMFStream::GetMediaSource(IMFMediaSource **ppMediaSource) {
    if (!ppMediaSource) return E_POINTER;
    *ppMediaSource = nullptr;
    ScopedCritSec lk(cs_);
    if (shutdown_ || !source_) return MF_E_SHUTDOWN;
    if (!source_->TryAddRef()) return MF_E_SHUTDOWN;
    *ppMediaSource = static_cast<IMFMediaSource *>(source_);
    return S_OK;
}

class AwaCastMFActivator final : public IMFActivate {
public:
    static HRESULT CreateInstance(ComPtr<AwaCastMFActivator> *out) {
        if (!out) return E_POINTER;
        out->Reset();
        auto *raw = new (std::nothrow) AwaCastMFActivator();
        if (!raw) return E_OUTOFMEMORY;
        ComPtr<AwaCastMFActivator> act = ComPtr<AwaCastMFActivator>::Attach(raw);
        HRESULT hr = act->Initialize();
        if (FAILED(hr)) return hr;
        *out = std::move(act);
        return S_OK;
    }

    ~AwaCastMFActivator() {
        activated_.Reset();
        attrs_.Reset();
        g_dllLocks.fetch_sub(1, std::memory_order_acq_rel);
    }

    STDMETHODIMP QueryInterface(REFIID riid, void **ppv) override {
        if (!ppv) return E_POINTER;
        if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IMFAttributes) ||
            IsEqualIID(riid, IID_IMFActivate)) {
            *ppv = static_cast<IMFActivate *>(this);
            AddRef();
            return S_OK;
        }
        *ppv = nullptr;
        return E_NOINTERFACE;
    }
    STDMETHODIMP_(ULONG) AddRef() override {
        return static_cast<ULONG>(ref_.fetch_add(1, std::memory_order_relaxed) + 1);
    }
    STDMETHODIMP_(ULONG) Release() override {
        ULONG r = static_cast<ULONG>(ref_.fetch_sub(1, std::memory_order_acq_rel) - 1);
        if (r == 0) delete this;
        return r;
    }

    // IMFActivate
    STDMETHODIMP ActivateObject(REFIID riid, void **ppv) override {
        if (!ppv) return E_POINTER;
        *ppv = nullptr;

        ComPtr<AwaCastMFSource> src;
        {
            ScopedCritSec lk(cs_);
            if (activated_ && !activated_->IsShutdown()) {
                src = activated_;
            }
        }
        if (!src) {
            ComPtr<AwaCastMFSource> created;
            HRESULT hr = AwaCastMFSource::CreateInstance(&created);
            if (FAILED(hr)) return hr;
            {
                ScopedCritSec lk(cs_);
                if (activated_ && !activated_->IsShutdown()) {
                    src = activated_;
                } else {
                    activated_ = created;
                    src = std::move(created);
                }
            }
            if (created) {
                created->Shutdown();
            }
        }
        return src->QueryInterface(riid, ppv);
    }
    STDMETHODIMP ShutdownObject() override {
        ComPtr<AwaCastMFSource> src;
        {
            ScopedCritSec lk(cs_);
            src.Swap(activated_);
        }
        if (src) {
            src->Shutdown();
        }
        return S_OK;
    }
    STDMETHODIMP DetachObject() override {
        ComPtr<AwaCastMFSource> src;
        {
            ScopedCritSec lk(cs_);
            src.Swap(activated_);
        }
        return S_OK;
    }

    // Delegate IMFAttributes to attrs_ with null guards
    STDMETHODIMP GetItem(REFGUID k, PROPVARIANT *v) override {
        return attrs_ ? attrs_->GetItem(k, v) : E_UNEXPECTED;
    }
    STDMETHODIMP GetItemType(REFGUID k, MF_ATTRIBUTE_TYPE *t) override {
        return attrs_ ? attrs_->GetItemType(k, t) : E_UNEXPECTED;
    }
    STDMETHODIMP CompareItem(REFGUID k, REFPROPVARIANT v, BOOL *r) override {
        return attrs_ ? attrs_->CompareItem(k, v, r) : E_UNEXPECTED;
    }
    STDMETHODIMP Compare(IMFAttributes *t, MF_ATTRIBUTES_MATCH_TYPE m, BOOL *r) override {
        return attrs_ ? attrs_->Compare(t, m, r) : E_UNEXPECTED;
    }
    STDMETHODIMP GetUINT32(REFGUID k, UINT32 *v) override {
        return attrs_ ? attrs_->GetUINT32(k, v) : E_UNEXPECTED;
    }
    STDMETHODIMP GetUINT64(REFGUID k, UINT64 *v) override {
        return attrs_ ? attrs_->GetUINT64(k, v) : E_UNEXPECTED;
    }
    STDMETHODIMP GetDouble(REFGUID k, double *v) override {
        return attrs_ ? attrs_->GetDouble(k, v) : E_UNEXPECTED;
    }
    STDMETHODIMP GetGUID(REFGUID k, GUID *v) override {
        return attrs_ ? attrs_->GetGUID(k, v) : E_UNEXPECTED;
    }
    STDMETHODIMP GetStringLength(REFGUID k, UINT32 *l) override {
        return attrs_ ? attrs_->GetStringLength(k, l) : E_UNEXPECTED;
    }
    STDMETHODIMP GetString(REFGUID k, LPWSTR s, UINT32 c, UINT32 *l) override {
        return attrs_ ? attrs_->GetString(k, s, c, l) : E_UNEXPECTED;
    }
    STDMETHODIMP GetAllocatedString(REFGUID k, LPWSTR *s, UINT32 *l) override {
        return attrs_ ? attrs_->GetAllocatedString(k, s, l) : E_UNEXPECTED;
    }
    STDMETHODIMP GetBlobSize(REFGUID k, UINT32 *s) override {
        return attrs_ ? attrs_->GetBlobSize(k, s) : E_UNEXPECTED;
    }
    STDMETHODIMP GetBlob(REFGUID k, UINT8 *b, UINT32 c, UINT32 *s) override {
        return attrs_ ? attrs_->GetBlob(k, b, c, s) : E_UNEXPECTED;
    }
    STDMETHODIMP GetAllocatedBlob(REFGUID k, UINT8 **b, UINT32 *s) override {
        return attrs_ ? attrs_->GetAllocatedBlob(k, b, s) : E_UNEXPECTED;
    }
    STDMETHODIMP GetUnknown(REFGUID k, REFIID r, LPVOID *p) override {
        return attrs_ ? attrs_->GetUnknown(k, r, p) : E_UNEXPECTED;
    }
    STDMETHODIMP SetItem(REFGUID k, REFPROPVARIANT v) override {
        return attrs_ ? attrs_->SetItem(k, v) : E_UNEXPECTED;
    }
    STDMETHODIMP DeleteItem(REFGUID k) override {
        return attrs_ ? attrs_->DeleteItem(k) : E_UNEXPECTED;
    }
    STDMETHODIMP DeleteAllItems() override {
        return attrs_ ? attrs_->DeleteAllItems() : E_UNEXPECTED;
    }
    STDMETHODIMP SetUINT32(REFGUID k, UINT32 v) override {
        return attrs_ ? attrs_->SetUINT32(k, v) : E_UNEXPECTED;
    }
    STDMETHODIMP SetUINT64(REFGUID k, UINT64 v) override {
        return attrs_ ? attrs_->SetUINT64(k, v) : E_UNEXPECTED;
    }
    STDMETHODIMP SetDouble(REFGUID k, double v) override {
        return attrs_ ? attrs_->SetDouble(k, v) : E_UNEXPECTED;
    }
    STDMETHODIMP SetGUID(REFGUID k, REFGUID v) override {
        return attrs_ ? attrs_->SetGUID(k, v) : E_UNEXPECTED;
    }
    STDMETHODIMP SetString(REFGUID k, LPCWSTR v) override {
        return attrs_ ? attrs_->SetString(k, v) : E_UNEXPECTED;
    }
    STDMETHODIMP SetBlob(REFGUID k, const UINT8 *b, UINT32 s) override {
        return attrs_ ? attrs_->SetBlob(k, b, s) : E_UNEXPECTED;
    }
    STDMETHODIMP SetUnknown(REFGUID k, IUnknown *u) override {
        return attrs_ ? attrs_->SetUnknown(k, u) : E_UNEXPECTED;
    }
    STDMETHODIMP LockStore() override { return attrs_ ? attrs_->LockStore() : E_UNEXPECTED; }
    STDMETHODIMP UnlockStore() override { return attrs_ ? attrs_->UnlockStore() : E_UNEXPECTED; }
    STDMETHODIMP GetCount(UINT32 *c) override {
        return attrs_ ? attrs_->GetCount(c) : E_UNEXPECTED;
    }
    STDMETHODIMP GetItemByIndex(UINT32 i, GUID *k, PROPVARIANT *v) override {
        return attrs_ ? attrs_->GetItemByIndex(i, k, v) : E_UNEXPECTED;
    }
    STDMETHODIMP CopyAllItems(IMFAttributes *d) override {
        return attrs_ ? attrs_->CopyAllItems(d) : E_UNEXPECTED;
    }

private:
    AwaCastMFActivator() : ref_(1) { g_dllLocks.fetch_add(1, std::memory_order_relaxed); }
    HRESULT Initialize() { return MFCreateAttributes(attrs_.Put(), 4); }

    std::atomic<long> ref_;
    CritSec cs_;
    ComPtr<IMFAttributes> attrs_;
    ComPtr<AwaCastMFSource> activated_;
};

class AwaCastMFClassFactory final : public IClassFactory {
public:
    AwaCastMFClassFactory() : ref_(1) { g_dllLocks.fetch_add(1, std::memory_order_relaxed); }
    ~AwaCastMFClassFactory() { g_dllLocks.fetch_sub(1, std::memory_order_acq_rel); }

    STDMETHODIMP QueryInterface(REFIID riid, void **ppv) override {
        if (!ppv) return E_POINTER;
        if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IClassFactory)) {
            *ppv = static_cast<IClassFactory *>(this);
            AddRef();
            return S_OK;
        }
        *ppv = nullptr;
        return E_NOINTERFACE;
    }
    STDMETHODIMP_(ULONG) AddRef() override {
        return static_cast<ULONG>(ref_.fetch_add(1, std::memory_order_relaxed) + 1);
    }
    STDMETHODIMP_(ULONG) Release() override {
        ULONG r = static_cast<ULONG>(ref_.fetch_sub(1, std::memory_order_acq_rel) - 1);
        if (r == 0) delete this;
        return r;
    }
    STDMETHODIMP CreateInstance(IUnknown *pUnkOuter, REFIID riid, void **ppv) override {
        if (!ppv) return E_POINTER;
        *ppv = nullptr;
        if (pUnkOuter) return CLASS_E_NOAGGREGATION;
        ComPtr<AwaCastMFActivator> act;
        HRESULT hr = AwaCastMFActivator::CreateInstance(&act);
        if (FAILED(hr)) return hr;
        return act->QueryInterface(riid, ppv);
    }
    STDMETHODIMP LockServer(BOOL fLock) override {
        if (fLock) {
            g_dllLocks.fetch_add(1, std::memory_order_relaxed);
        } else {
            g_dllLocks.fetch_sub(1, std::memory_order_acq_rel);
        }
        return S_OK;
    }

private:
    std::atomic<long> ref_;
};

// ============================================================================
// C ABI for Rust awacast-core lifecycle control
// ============================================================================
static SRWLOCK g_vcamLock = SRWLOCK_INIT;
static IMFVirtualCamera *g_vcam = nullptr;
static HMODULE g_mfSensorGroup = nullptr;
static bool g_mfStarted = false;
static bool g_comInitByUs = false;
static DWORD g_comInitThreadId = 0;

extern "C" int awacast_mf_vcam_is_supported(void) {
    if (!IsWindows11OrGreater()) return 0;
    ScopedHModule mod(LoadLibraryW(L"mfsensorgroup.dll"));
    if (!mod) return 0;
    auto fn = reinterpret_cast<PFN_MFCreateVirtualCamera>(
        GetProcAddress(mod.Get(), "MFCreateVirtualCamera"));
    return fn ? 1 : 0;
}

extern "C" int awacast_mf_vcam_start(const wchar_t *friendly_name) {
    ScopedSrwLock lk(g_vcamLock);
    if (g_vcam) return 0;
    if (!IsWindows11OrGreater()) return -1;

    ScopedHModule loaded_mod;
    HMODULE mod = g_mfSensorGroup;
    if (!mod) {
        loaded_mod.Reset(LoadLibraryW(L"mfsensorgroup.dll"));
        if (!loaded_mod) return -2;
        mod = loaded_mod.Get();
    }
    auto fn = reinterpret_cast<PFN_MFCreateVirtualCamera>(
        GetProcAddress(mod, "MFCreateVirtualCamera"));
    if (!fn) return -3;

    const HRESULT co_hr = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    const bool com_we_inited = SUCCEEDED(co_hr);
    if (FAILED(co_hr) && co_hr != RPC_E_CHANGED_MODE) {
        return static_cast<int>(co_hr);
    }

    const HRESULT mf_hr = MFStartup(MF_VERSION, MFSTARTUP_LITE);
    if (FAILED(mf_hr)) {
        if (com_we_inited) CoUninitialize();
        return static_cast<int>(mf_hr);
    }

    const wchar_t *name = (friendly_name && friendly_name[0]) ? friendly_name : kFriendlyName;
    ComPtr<IMFVirtualCamera> vcam;
    HRESULT hr = fn(MFVirtualCameraType_SoftwareCameraSource, MFVirtualCameraLifetime_Session,
                    MFVirtualCameraAccess_CurrentUser, name, kClsidStr, nullptr, 0, vcam.Put());
    if (FAILED(hr) || !vcam) {
        MFShutdown();
        if (com_we_inited) CoUninitialize();
        return static_cast<int>(FAILED(hr) ? hr : E_POINTER);
    }
    hr = vcam->Start(nullptr);
    if (FAILED(hr)) {
        vcam->Shutdown();
        vcam.Reset();
        MFShutdown();
        if (com_we_inited) CoUninitialize();
        return static_cast<int>(hr);
    }

    if (loaded_mod) {
        g_mfSensorGroup = loaded_mod.Detach();
    }
    g_vcam = vcam.Detach();
    g_mfStarted = true;
    g_comInitByUs = com_we_inited;
    g_comInitThreadId = com_we_inited ? GetCurrentThreadId() : 0;
    return 0;
}

extern "C" void awacast_mf_vcam_stop(void) {
    ScopedSrwLock lk(g_vcamLock);
    ComPtr<IMFVirtualCamera> vcam = ComPtr<IMFVirtualCamera>::Attach(g_vcam);
    g_vcam = nullptr;
    const bool mf_started = g_mfStarted;
    g_mfStarted = false;
    const bool com_we_inited = g_comInitByUs;
    const DWORD com_tid = g_comInitThreadId;
    g_comInitByUs = false;
    g_comInitThreadId = 0;
    ScopedHModule mod(g_mfSensorGroup);
    g_mfSensorGroup = nullptr;

    if (vcam) {
        vcam->Stop();
        vcam->Shutdown();
        vcam.Reset();
    }
    if (mf_started) {
        MFShutdown();
    }
    if (com_we_inited && com_tid == GetCurrentThreadId()) {
        CoUninitialize();
    }
    // `mod` frees mfsensorgroup.dll only after vcam release and MFShutdown.
}

BOOL APIENTRY DllMain(HINSTANCE hInst, DWORD reason, LPVOID) {
    if (reason == DLL_PROCESS_ATTACH) {
        g_hInstance = hInst;
        DisableThreadLibraryCalls(hInst);
    }
    return TRUE;
}

STDAPI DllCanUnloadNow(void) {
    return (g_dllLocks.load(std::memory_order_acquire) == 0) ? S_OK : S_FALSE;
}

STDAPI DllGetClassObject(REFCLSID rclsid, REFIID riid, LPVOID *ppv) {
    if (!ppv) return E_POINTER;
    *ppv = nullptr;
    if (!IsEqualCLSID(rclsid, CLSID_AwaCastMFVirtualCam)) return CLASS_E_CLASSNOTAVAILABLE;
    auto *raw = new (std::nothrow) AwaCastMFClassFactory();
    if (!raw) return E_OUTOFMEMORY;
    ComPtr<AwaCastMFClassFactory> factory = ComPtr<AwaCastMFClassFactory>::Attach(raw);
    return factory->QueryInterface(riid, ppv);
}

static HRESULT SetRegStr(HKEY root, const wchar_t *subkey, const wchar_t *name,
                         const wchar_t *val) {
    ScopedRegKey key;
    LONG r = RegCreateKeyExW(root, subkey, 0, nullptr, REG_OPTION_NON_VOLATILE, KEY_WRITE, nullptr,
                             key.Put(), nullptr);
    if (r != ERROR_SUCCESS) return HRESULT_FROM_WIN32(r);
    r = RegSetValueExW(key.Get(), name, 0, REG_SZ, reinterpret_cast<const BYTE *>(val),
                       static_cast<DWORD>((wcslen(val) + 1) * sizeof(wchar_t)));
    return HRESULT_FROM_WIN32(r);
}

STDAPI DllRegisterServer(void) {
    std::wstring dll_path;
    if (!GetCurrentModulePath(g_hInstance, &dll_path)) return E_FAIL;

    std::wstring clsid_key = std::wstring(L"CLSID\\") + kClsidStr;
    std::wstring inproc_key = clsid_key + L"\\InprocServer32";
    HRESULT hr = SetRegStr(HKEY_CLASSES_ROOT, clsid_key.c_str(), nullptr, kFriendlyName);
    if (FAILED(hr)) return hr;
    hr = SetRegStr(HKEY_CLASSES_ROOT, inproc_key.c_str(), nullptr, dll_path.c_str());
    if (FAILED(hr)) return hr;
    return SetRegStr(HKEY_CLASSES_ROOT, inproc_key.c_str(), L"ThreadingModel", L"Both");
}

STDAPI DllUnregisterServer(void) {
    std::wstring clsid_key = std::wstring(L"CLSID\\") + kClsidStr;
    RegDeleteTreeW(HKEY_CLASSES_ROOT, clsid_key.c_str());
    return S_OK;
}
