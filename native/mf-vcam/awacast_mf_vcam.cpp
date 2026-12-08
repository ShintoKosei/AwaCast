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
#include <cstdint>
#include <cstring>
#include <mutex>
#include <string>
#include <vector>

#include "shared-memory-queue.h"
#include "sleepto.h"
#include "tiny-nv12-scale.h"

// Freshly generated AwaCast Media Foundation Virtual Camera Activator CLSID
// {9A3C48E1-7D24-4F92-B6E5-3F1A84C29D70}
static const GUID CLSID_AwaCastMFVirtualCam = {
    0x9a3c48e1, 0x7d24, 0x4f92, {0xb6, 0xe5, 0x3f, 0x1a, 0x84, 0xc2, 0x9d, 0x70}};
static constexpr wchar_t kClsidStr[] = L"{9A3C48E1-7D24-4F92-B6E5-3F1A84C29D70}";
static constexpr wchar_t kFriendlyName[] = L"AwaCast Virtual Camera";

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

static bool IsWindows11OrGreater() {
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
                                   IMFMediaType **out) {
    IMFMediaType *mt = nullptr;
    HRESULT hr = MFCreateMediaType(&mt);
    if (FAILED(hr)) return hr;
    mt->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
    mt->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_NV12);
    mt->SetUINT32(MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
    mt->SetUINT32(MF_MT_ALL_SAMPLES_INDEPENDENT, TRUE);
    MFSetAttributeSize(mt, MF_MT_FRAME_SIZE, w, h);
    MFSetAttributeRatio(mt, MF_MT_FRAME_RATE, fps_num, fps_den);
    MFSetAttributeRatio(mt, MF_MT_PIXEL_ASPECT_RATIO, 1, 1);
    mt->SetUINT32(MF_MT_DEFAULT_STRIDE, w);
    mt->SetUINT32(MF_MT_SAMPLE_SIZE, w * h * 3 / 2);
    *out = mt;
    return S_OK;
}

static void FillNv12Standby(uint8_t *dst, uint32_t w, uint32_t h) {
    const size_t y_size = static_cast<size_t>(w) * h;
    std::memset(dst, 16, y_size);
    std::memset(dst + y_size, 128, y_size / 2);
}

class AwaCastMFSource;

class AwaCastMFStream final : public IMFMediaStream {
public:
    AwaCastMFStream(AwaCastMFSource *source, IMFStreamDescriptor *sd)
        : ref_(1), source_(source), sd_(sd) {
        g_dllLocks.fetch_add(1, std::memory_order_relaxed);
        if (sd_) sd_->AddRef();
        MFCreateEventQueue(&events_);
    }
    ~AwaCastMFStream() {
        Shutdown();
        if (sd_) sd_->Release();
        if (events_) events_->Release();
        g_dllLocks.fetch_sub(1, std::memory_order_relaxed);
    }

    HRESULT Start(const PROPVARIANT *pos) {
        std::lock_guard<std::mutex> lk(mu_);
        if (shutdown_) return MF_E_SHUTDOWN;
        running_ = true;
        if (!vq_) vq_ = video_queue_open();
        PROPVARIANT empty;
        PropVariantInit(&empty);
        return events_->QueueEventParamVar(MEStreamStarted, GUID_NULL, S_OK, pos ? pos : &empty);
    }
    HRESULT Stop() {
        std::lock_guard<std::mutex> lk(mu_);
        if (shutdown_) return MF_E_SHUTDOWN;
        running_ = false;
        if (vq_) {
            video_queue_close(vq_);
            vq_ = nullptr;
        }
        return events_->QueueEventParamVar(MEStreamStopped, GUID_NULL, S_OK, nullptr);
    }
    HRESULT Shutdown() {
        std::lock_guard<std::mutex> lk(mu_);
        if (shutdown_) return S_OK;
        shutdown_ = true;
        running_ = false;
        if (vq_) {
            video_queue_close(vq_);
            vq_ = nullptr;
        }
        if (events_) events_->Shutdown();
        return S_OK;
    }

    // IUnknown
    STDMETHODIMP QueryInterface(REFIID riid, void **ppv) override {
        if (!ppv) return E_POINTER;
        if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IMFMediaEventGenerator) ||
            IsEqualIID(riid, IID_IMFMediaStream)) {
            *ppv = static_cast<IMFMediaStream *>(this);
            AddRef();
            return S_OK;
        }
        *ppv = nullptr;
        return E_NOINTERFACE;
    }
    STDMETHODIMP_(ULONG) AddRef() override { return static_cast<ULONG>(ref_.fetch_add(1) + 1); }
    STDMETHODIMP_(ULONG) Release() override {
        ULONG r = static_cast<ULONG>(ref_.fetch_sub(1) - 1);
        if (r == 0) delete this;
        return r;
    }

    // IMFMediaEventGenerator
    STDMETHODIMP GetEvent(DWORD dwFlags, IMFMediaEvent **ppEvent) override {
        if (!events_) return MF_E_SHUTDOWN;
        return events_->GetEvent(dwFlags, ppEvent);
    }
    STDMETHODIMP BeginGetEvent(IMFAsyncCallback *pCallback, IUnknown *punkState) override {
        if (!events_) return MF_E_SHUTDOWN;
        return events_->BeginGetEvent(pCallback, punkState);
    }
    STDMETHODIMP EndGetEvent(IMFAsyncResult *pResult, IMFMediaEvent **ppEvent) override {
        if (!events_) return MF_E_SHUTDOWN;
        return events_->EndGetEvent(pResult, ppEvent);
    }
    STDMETHODIMP QueueEvent(MediaEventType met, REFGUID guidExtendedType, HRESULT hrStatus,
                            const PROPVARIANT *pvValue) override {
        if (!events_) return MF_E_SHUTDOWN;
        return events_->QueueEventParamVar(met, guidExtendedType, hrStatus, pvValue);
    }

    // IMFMediaStream
    STDMETHODIMP GetMediaSource(IMFMediaSource **ppMediaSource) override;
    STDMETHODIMP GetStreamDescriptor(IMFStreamDescriptor **ppStreamDescriptor) override {
        if (!ppStreamDescriptor) return E_POINTER;
        std::lock_guard<std::mutex> lk(mu_);
        if (shutdown_) return MF_E_SHUTDOWN;
        *ppStreamDescriptor = sd_;
        if (sd_) sd_->AddRef();
        return S_OK;
    }
    STDMETHODIMP RequestSample(IUnknown *pToken) override {
        std::lock_guard<std::mutex> lk(mu_);
        if (shutdown_) return MF_E_SHUTDOWN;
        if (!running_) return MF_E_MEDIA_SOURCE_WRONGSTATE;

        uint32_t dst_w = 1280, dst_h = 720;
        uint32_t fps_num = 30, fps_den = 1;
        IMFMediaTypeHandler *handler = nullptr;
        if (sd_ && SUCCEEDED(sd_->GetMediaTypeHandler(&handler)) && handler) {
            IMFMediaType *cur = nullptr;
            if (SUCCEEDED(handler->GetCurrentMediaType(&cur)) && cur) {
                MFGetAttributeSize(cur, MF_MT_FRAME_SIZE, &dst_w, &dst_h);
                MFGetAttributeRatio(cur, MF_MT_FRAME_RATE, &fps_num, &fps_den);
                cur->Release();
            }
            handler->Release();
        }
        uint64_t interval =
            (fps_num > 0) ? (10000000ULL * fps_den / fps_num) : 333333ULL;

        IMFSample *sample = nullptr;
        IMFMediaBuffer *buffer = nullptr;
        const DWORD byte_len = dst_w * dst_h * 3 / 2;
        HRESULT hr = MFCreateSample(&sample);
        if (FAILED(hr)) return hr;
        hr = MFCreateMemoryBuffer(byte_len, &buffer);
        if (FAILED(hr)) {
            sample->Release();
            return hr;
        }

        BYTE *dst = nullptr;
        if (SUCCEEDED(buffer->Lock(&dst, nullptr, nullptr)) && dst) {
            bool got_frame = false;
            if (!vq_) vq_ = video_queue_open();
            if (vq_) {
                enum queue_state st = video_queue_state(vq_);
                if (st == SHARED_QUEUE_STATE_STOPPING || st == SHARED_QUEUE_STATE_INVALID) {
                    video_queue_close(vq_);
                    vq_ = nullptr;
                } else if (st == SHARED_QUEUE_STATE_READY) {
                    uint32_t src_cx = 0, src_cy = 0;
                    uint64_t q_iv = 0;
                    video_queue_get_info(vq_, &src_cx, &src_cy, &q_iv);
                    if (src_cx >= 16 && src_cy >= 16) {
                        nv12_scale_t sc{};
                        nv12_scale_init(&sc, TARGET_FORMAT_NV12, static_cast<int>(dst_w),
                                        static_cast<int>(dst_h), static_cast<int>(src_cx),
                                        static_cast<int>(src_cy));
                        uint64_t ts = 0;
                        if (video_queue_read(vq_, &sc, dst, &ts)) {
                            got_frame = true;
                        }
                    }
                }
            }
            if (!got_frame) {
                FillNv12Standby(dst, dst_w, dst_h);
            }
            buffer->Unlock();
            buffer->SetCurrentLength(byte_len);
        }

        sample->AddBuffer(buffer);
        buffer->Release();
        sample->SetSampleTime(static_cast<LONGLONG>(gettime_100ns()));
        sample->SetSampleDuration(static_cast<LONGLONG>(interval));
        if (pToken) {
            sample->SetUnknown(MFSampleExtension_Token, pToken);
        }
        hr = events_->QueueEventParamUnk(MEMediaSample, GUID_NULL, S_OK, sample);
        sample->Release();
        return hr;
    }

private:
    std::atomic<long> ref_;
    std::mutex mu_;
    AwaCastMFSource *source_;
    IMFStreamDescriptor *sd_;
    IMFMediaEventQueue *events_ = nullptr;
    video_queue_t *vq_ = nullptr;
    bool running_ = false;
    bool shutdown_ = false;
};

class AwaCastMFSource final : public IMFMediaSourceEx, public IMFGetService, public IKsControl {
public:
    AwaCastMFSource() : ref_(1) {
        g_dllLocks.fetch_add(1, std::memory_order_relaxed);
        MFCreateEventQueue(&events_);
        MFCreateAttributes(&attrs_, 4);
        if (attrs_) {
            attrs_->SetUINT32(MF_VIRTUALCAMERA_PROVIDE_ASSOCIATED_CAMERA_SOURCES, 0);
        }

        // Advertise common landscape + portrait resolutions so FrameServer / Camera App / Teams
        // can negotiate seamlessly, with current AwaCastVideoQueue resolution placed first.
        std::vector<std::pair<uint32_t, uint32_t>> modes = {
            {1920, 1080}, {1280, 720}, {1080, 1920}, {720, 1280}, {2560, 1440}, {640, 480}};
        video_queue_t *vq = video_queue_open();
        if (vq) {
            uint32_t cx = 0, cy = 0;
            uint64_t iv = 0;
            video_queue_get_info(vq, &cx, &cy, &iv);
            if (cx >= 16 && cy >= 16) {
                modes.insert(modes.begin(), {cx, cy});
            }
            video_queue_close(vq);
        }

        std::vector<IMFMediaType *> types;
        for (const auto &m : modes) {
            IMFMediaType *mt = nullptr;
            if (SUCCEEDED(CreateNv12MediaType(m.first, m.second, 30, 1, &mt)) && mt) {
                types.push_back(mt);
            }
        }

        IMFStreamDescriptor *sd = nullptr;
        if (!types.empty() &&
            SUCCEEDED(MFCreateStreamDescriptor(0, static_cast<DWORD>(types.size()), types.data(),
                                               &sd)) &&
            sd) {
            IMFMediaTypeHandler *handler = nullptr;
            if (SUCCEEDED(sd->GetMediaTypeHandler(&handler)) && handler) {
                handler->SetCurrentMediaType(types[0]);
                handler->Release();
            }
            sd->SetGUID(MF_SD_STREAM_NAME, PINNAME_VIDEO_CAPTURE);
            MFCreatePresentationDescriptor(1, &sd, &pd_);
            if (pd_) pd_->SelectStream(0);
            stream_ = new AwaCastMFStream(this, sd);
            sd->Release();
        }
        for (auto *mt : types) mt->Release();
    }

    ~AwaCastMFSource() {
        Shutdown();
        if (stream_) stream_->Release();
        if (pd_) pd_->Release();
        if (attrs_) attrs_->Release();
        if (events_) events_->Release();
        g_dllLocks.fetch_sub(1, std::memory_order_relaxed);
    }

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
    STDMETHODIMP_(ULONG) AddRef() override { return static_cast<ULONG>(ref_.fetch_add(1) + 1); }
    STDMETHODIMP_(ULONG) Release() override {
        ULONG r = static_cast<ULONG>(ref_.fetch_sub(1) - 1);
        if (r == 0) delete this;
        return r;
    }

    // IMFMediaEventGenerator
    STDMETHODIMP GetEvent(DWORD dwFlags, IMFMediaEvent **ppEvent) override {
        return events_ ? events_->GetEvent(dwFlags, ppEvent) : MF_E_SHUTDOWN;
    }
    STDMETHODIMP BeginGetEvent(IMFAsyncCallback *pCallback, IUnknown *punkState) override {
        return events_ ? events_->BeginGetEvent(pCallback, punkState) : MF_E_SHUTDOWN;
    }
    STDMETHODIMP EndGetEvent(IMFAsyncResult *pResult, IMFMediaEvent **ppEvent) override {
        return events_ ? events_->EndGetEvent(pResult, ppEvent) : MF_E_SHUTDOWN;
    }
    STDMETHODIMP QueueEvent(MediaEventType met, REFGUID guidExtendedType, HRESULT hrStatus,
                            const PROPVARIANT *pvValue) override {
        return events_ ? events_->QueueEventParamVar(met, guidExtendedType, hrStatus, pvValue)
                       : MF_E_SHUTDOWN;
    }

    // IMFMediaSource
    STDMETHODIMP GetCharacteristics(DWORD *pdwCharacteristics) override {
        if (!pdwCharacteristics) return E_POINTER;
        *pdwCharacteristics = MFMEDIASOURCE_IS_LIVE;
        return S_OK;
    }
    STDMETHODIMP CreatePresentationDescriptor(IMFPresentationDescriptor **ppPD) override {
        if (!ppPD) return E_POINTER;
        std::lock_guard<std::mutex> lk(mu_);
        if (shutdown_ || !pd_) return MF_E_SHUTDOWN;
        return pd_->Clone(ppPD);
    }
    STDMETHODIMP Start(IMFPresentationDescriptor *pPD, const GUID *pguidTimeFormat,
                       const PROPVARIANT *pvarStartPosition) override {
        std::lock_guard<std::mutex> lk(mu_);
        if (shutdown_) return MF_E_SHUTDOWN;
        if (pguidTimeFormat && !IsEqualGUID(*pguidTimeFormat, GUID_NULL))
            return MF_E_UNSUPPORTED_TIME_FORMAT;
        if (stream_) {
            events_->QueueEventParamUnk(MENewStream, GUID_NULL, S_OK, stream_);
            stream_->Start(pvarStartPosition);
        }
        PROPVARIANT empty;
        PropVariantInit(&empty);
        return events_->QueueEventParamVar(MESourceStarted, GUID_NULL, S_OK,
                                           pvarStartPosition ? pvarStartPosition : &empty);
    }
    STDMETHODIMP Stop() override {
        std::lock_guard<std::mutex> lk(mu_);
        if (shutdown_) return MF_E_SHUTDOWN;
        if (stream_) stream_->Stop();
        return events_->QueueEventParamVar(MESourceStopped, GUID_NULL, S_OK, nullptr);
    }
    STDMETHODIMP Pause() override { return MF_E_INVALID_STATE_TRANSITION; }
    STDMETHODIMP Shutdown() override {
        std::lock_guard<std::mutex> lk(mu_);
        if (shutdown_) return S_OK;
        shutdown_ = true;
        if (stream_) stream_->Shutdown();
        if (events_) events_->Shutdown();
        return S_OK;
    }

    // IMFMediaSourceEx
    STDMETHODIMP GetSourceAttributes(IMFAttributes **ppAttributes) override {
        if (!ppAttributes) return E_POINTER;
        *ppAttributes = attrs_;
        if (attrs_) attrs_->AddRef();
        return S_OK;
    }
    STDMETHODIMP GetStreamAttributes(DWORD, IMFAttributes **ppAttributes) override {
        if (!ppAttributes) return E_POINTER;
        return MFCreateAttributes(ppAttributes, 0);
    }
    STDMETHODIMP SetD3DManager(IUnknown *) override { return S_OK; }

    // IMFGetService
    STDMETHODIMP GetService(REFGUID, REFIID riid, LPVOID *ppvObject) override {
        return QueryInterface(riid, ppvObject);
    }

    // IKsControl (no custom KS properties; return E_PROP_SET_UNSUPPORTED cleanly)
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
    std::atomic<long> ref_;
    std::mutex mu_;
    IMFMediaEventQueue *events_ = nullptr;
    IMFAttributes *attrs_ = nullptr;
    IMFPresentationDescriptor *pd_ = nullptr;
    AwaCastMFStream *stream_ = nullptr;
    bool shutdown_ = false;
};

STDMETHODIMP AwaCastMFStream::GetMediaSource(IMFMediaSource **ppMediaSource) {
    if (!ppMediaSource) return E_POINTER;
    if (!source_) return MF_E_SHUTDOWN;
    *ppMediaSource = source_;
    source_->AddRef();
    return S_OK;
}

class AwaCastMFActivator final : public IMFActivate {
public:
    AwaCastMFActivator() : ref_(1) {
        g_dllLocks.fetch_add(1, std::memory_order_relaxed);
        MFCreateAttributes(&attrs_, 4);
    }
    ~AwaCastMFActivator() {
        if (attrs_) attrs_->Release();
        g_dllLocks.fetch_sub(1, std::memory_order_relaxed);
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
    STDMETHODIMP_(ULONG) AddRef() override { return static_cast<ULONG>(ref_.fetch_add(1) + 1); }
    STDMETHODIMP_(ULONG) Release() override {
        ULONG r = static_cast<ULONG>(ref_.fetch_sub(1) - 1);
        if (r == 0) delete this;
        return r;
    }

    // IMFActivate
    STDMETHODIMP ActivateObject(REFIID riid, void **ppv) override {
        auto *src = new AwaCastMFSource();
        HRESULT hr = src->QueryInterface(riid, ppv);
        src->Release();
        return hr;
    }
    STDMETHODIMP ShutdownObject() override { return S_OK; }
    STDMETHODIMP DetachObject() override { return S_OK; }

    // Delegate IMFAttributes to attrs_
    STDMETHODIMP GetItem(REFGUID k, PROPVARIANT *v) override { return attrs_->GetItem(k, v); }
    STDMETHODIMP GetItemType(REFGUID k, MF_ATTRIBUTE_TYPE *t) override { return attrs_->GetItemType(k, t); }
    STDMETHODIMP CompareItem(REFGUID k, REFPROPVARIANT v, BOOL *r) override { return attrs_->CompareItem(k, v, r); }
    STDMETHODIMP Compare(IMFAttributes *t, MF_ATTRIBUTES_MATCH_TYPE m, BOOL *r) override { return attrs_->Compare(t, m, r); }
    STDMETHODIMP GetUINT32(REFGUID k, UINT32 *v) override { return attrs_->GetUINT32(k, v); }
    STDMETHODIMP GetUINT64(REFGUID k, UINT64 *v) override { return attrs_->GetUINT64(k, v); }
    STDMETHODIMP GetDouble(REFGUID k, double *v) override { return attrs_->GetDouble(k, v); }
    STDMETHODIMP GetGUID(REFGUID k, GUID *v) override { return attrs_->GetGUID(k, v); }
    STDMETHODIMP GetStringLength(REFGUID k, UINT32 *l) override { return attrs_->GetStringLength(k, l); }
    STDMETHODIMP GetString(REFGUID k, LPWSTR s, UINT32 c, UINT32 *l) override { return attrs_->GetString(k, s, c, l); }
    STDMETHODIMP GetAllocatedString(REFGUID k, LPWSTR *s, UINT32 *l) override { return attrs_->GetAllocatedString(k, s, l); }
    STDMETHODIMP GetBlobSize(REFGUID k, UINT32 *s) override { return attrs_->GetBlobSize(k, s); }
    STDMETHODIMP GetBlob(REFGUID k, UINT8 *b, UINT32 c, UINT32 *s) override { return attrs_->GetBlob(k, b, c, s); }
    STDMETHODIMP GetAllocatedBlob(REFGUID k, UINT8 **b, UINT32 *s) override { return attrs_->GetAllocatedBlob(k, b, s); }
    STDMETHODIMP GetUnknown(REFGUID k, REFIID r, LPVOID *p) override { return attrs_->GetUnknown(k, r, p); }
    STDMETHODIMP SetItem(REFGUID k, REFPROPVARIANT v) override { return attrs_->SetItem(k, v); }
    STDMETHODIMP DeleteItem(REFGUID k) override { return attrs_->DeleteItem(k); }
    STDMETHODIMP DeleteAllItems() override { return attrs_->DeleteAllItems(); }
    STDMETHODIMP SetUINT32(REFGUID k, UINT32 v) override { return attrs_->SetUINT32(k, v); }
    STDMETHODIMP SetUINT64(REFGUID k, UINT64 v) override { return attrs_->SetUINT64(k, v); }
    STDMETHODIMP SetDouble(REFGUID k, double v) override { return attrs_->SetDouble(k, v); }
    STDMETHODIMP SetGUID(REFGUID k, REFGUID v) override { return attrs_->SetGUID(k, v); }
    STDMETHODIMP SetString(REFGUID k, LPCWSTR v) override { return attrs_->SetString(k, v); }
    STDMETHODIMP SetBlob(REFGUID k, const UINT8 *b, UINT32 s) override { return attrs_->SetBlob(k, b, s); }
    STDMETHODIMP SetUnknown(REFGUID k, IUnknown *u) override { return attrs_->SetUnknown(k, u); }
    STDMETHODIMP LockStore() override { return attrs_->LockStore(); }
    STDMETHODIMP UnlockStore() override { return attrs_->UnlockStore(); }
    STDMETHODIMP GetCount(UINT32 *c) override { return attrs_->GetCount(c); }
    STDMETHODIMP GetItemByIndex(UINT32 i, GUID *k, PROPVARIANT *v) override { return attrs_->GetItemByIndex(i, k, v); }
    STDMETHODIMP CopyAllItems(IMFAttributes *d) override { return attrs_->CopyAllItems(d); }

private:
    std::atomic<long> ref_;
    IMFAttributes *attrs_ = nullptr;
};

class AwaCastMFClassFactory final : public IClassFactory {
public:
    AwaCastMFClassFactory() : ref_(1) { g_dllLocks.fetch_add(1, std::memory_order_relaxed); }
    ~AwaCastMFClassFactory() { g_dllLocks.fetch_sub(1, std::memory_order_relaxed); }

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
    STDMETHODIMP_(ULONG) AddRef() override { return static_cast<ULONG>(ref_.fetch_add(1) + 1); }
    STDMETHODIMP_(ULONG) Release() override {
        ULONG r = static_cast<ULONG>(ref_.fetch_sub(1) - 1);
        if (r == 0) delete this;
        return r;
    }
    STDMETHODIMP CreateInstance(IUnknown *pUnkOuter, REFIID riid, void **ppv) override {
        if (pUnkOuter) return CLASS_E_NOAGGREGATION;
        auto *act = new AwaCastMFActivator();
        HRESULT hr = act->QueryInterface(riid, ppv);
        act->Release();
        return hr;
    }
    STDMETHODIMP LockServer(BOOL fLock) override {
        if (fLock)
            g_dllLocks.fetch_add(1, std::memory_order_relaxed);
        else
            g_dllLocks.fetch_sub(1, std::memory_order_relaxed);
        return S_OK;
    }

private:
    std::atomic<long> ref_;
};

// ============================================================================
// C ABI for Rust awacast-core lifecycle control
// ============================================================================
static std::mutex g_vcamMu;
static IMFVirtualCamera *g_vcam = nullptr;
static HMODULE g_mfSensorGroup = nullptr;

extern "C" int awacast_mf_vcam_is_supported(void) {
    if (!IsWindows11OrGreater()) return 0;
    HMODULE mod = LoadLibraryW(L"mfsensorgroup.dll");
    if (!mod) return 0;
    auto fn = reinterpret_cast<PFN_MFCreateVirtualCamera>(
        GetProcAddress(mod, "MFCreateVirtualCamera"));
    FreeLibrary(mod);
    return fn ? 1 : 0;
}

extern "C" int awacast_mf_vcam_start(const wchar_t *friendly_name) {
    std::lock_guard<std::mutex> lk(g_vcamMu);
    if (g_vcam) return 0;
    if (!IsWindows11OrGreater()) return -1;

    if (!g_mfSensorGroup) {
        g_mfSensorGroup = LoadLibraryW(L"mfsensorgroup.dll");
        if (!g_mfSensorGroup) return -2;
    }
    auto fn = reinterpret_cast<PFN_MFCreateVirtualCamera>(
        GetProcAddress(g_mfSensorGroup, "MFCreateVirtualCamera"));
    if (!fn) return -3;

    CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    MFStartup(MF_VERSION, MFSTARTUP_LITE);

    const wchar_t *name = (friendly_name && friendly_name[0]) ? friendly_name : kFriendlyName;
    IMFVirtualCamera *vcam = nullptr;
    HRESULT hr = fn(MFVirtualCameraType_SoftwareCameraSource, MFVirtualCameraLifetime_Session,
                    MFVirtualCameraAccess_CurrentUser, name, kClsidStr, nullptr, 0, &vcam);
    if (FAILED(hr) || !vcam) {
        return static_cast<int>(hr);
    }
    hr = vcam->Start(nullptr);
    if (FAILED(hr)) {
        vcam->Shutdown();
        vcam->Release();
        return static_cast<int>(hr);
    }
    g_vcam = vcam;
    return 0;
}

extern "C" void awacast_mf_vcam_stop(void) {
    std::lock_guard<std::mutex> lk(g_vcamMu);
    if (g_vcam) {
        g_vcam->Stop();
        g_vcam->Shutdown();
        g_vcam->Release();
        g_vcam = nullptr;
    }
}

BOOL APIENTRY DllMain(HINSTANCE hInst, DWORD reason, LPVOID) {
    if (reason == DLL_PROCESS_ATTACH) {
        g_hInstance = hInst;
        DisableThreadLibraryCalls(hInst);
    }
    return TRUE;
}

STDAPI DllCanUnloadNow(void) { return (g_dllLocks.load() == 0) ? S_OK : S_FALSE; }

STDAPI DllGetClassObject(REFCLSID rclsid, REFIID riid, LPVOID *ppv) {
    if (!IsEqualCLSID(rclsid, CLSID_AwaCastMFVirtualCam)) return CLASS_E_CLASSNOTAVAILABLE;
    auto *factory = new AwaCastMFClassFactory();
    HRESULT hr = factory->QueryInterface(riid, ppv);
    factory->Release();
    return hr;
}

static HRESULT SetRegStr(HKEY root, const wchar_t *subkey, const wchar_t *name,
                         const wchar_t *val) {
    HKEY key = nullptr;
    LONG r = RegCreateKeyExW(root, subkey, 0, nullptr, REG_OPTION_NON_VOLATILE, KEY_WRITE, nullptr,
                             &key, nullptr);
    if (r != ERROR_SUCCESS) return HRESULT_FROM_WIN32(r);
    r = RegSetValueExW(key, name, 0, REG_SZ, reinterpret_cast<const BYTE *>(val),
                       static_cast<DWORD>((wcslen(val) + 1) * sizeof(wchar_t)));
    RegCloseKey(key);
    return HRESULT_FROM_WIN32(r);
}

STDAPI DllRegisterServer(void) {
    wchar_t dll_path[MAX_PATH] = {};
    if (!GetModuleFileNameW(g_hInstance, dll_path, MAX_PATH)) return E_FAIL;
    std::wstring clsid_key = std::wstring(L"CLSID\\") + kClsidStr;
    std::wstring inproc_key = clsid_key + L"\\InprocServer32";
    HRESULT hr = SetRegStr(HKEY_CLASSES_ROOT, clsid_key.c_str(), nullptr, kFriendlyName);
    if (FAILED(hr)) return hr;
    hr = SetRegStr(HKEY_CLASSES_ROOT, inproc_key.c_str(), nullptr, dll_path);
    if (FAILED(hr)) return hr;
    return SetRegStr(HKEY_CLASSES_ROOT, inproc_key.c_str(), L"ThreadingModel", L"Both");
}

STDAPI DllUnregisterServer(void) {
    std::wstring clsid_key = std::wstring(L"CLSID\\") + kClsidStr;
    RegDeleteTreeW(HKEY_CLASSES_ROOT, clsid_key.c_str());
    return S_OK;
}
