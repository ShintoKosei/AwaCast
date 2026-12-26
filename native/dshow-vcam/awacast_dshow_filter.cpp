/*
 * AwaCast DirectShow Virtual Camera Source Filter (NV12 native zero-copy)
 * Copyright (C) 2026 ShintoKosei
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

#include <windows.h>
#include <dshow.h>
#include <dvdmedia.h>
#include <ks.h>
#include <ksmedia.h>
#include <ksproxy.h>
#include <strsafe.h>

#include <atomic>
#include <climits>
#include <cstdint>
#include <cstring>
#include <memory>
#include <new>
#include <string>
#include <utility>
#include <vector>

#define AWACAST_RAII_ENABLE_DSHOW 1
#include "vcam_raii.hpp"
#include "shared-memory-queue.h"
#include "sleepto.h"
#include "tiny-nv12-scale.h"

using awacast::ComPtr;
using awacast::CopyMediaTypeTo;
using awacast::CritSec;
using awacast::DeleteMediaTypePtr;
using awacast::GetCurrentModulePath;
using awacast::ScopedComInit;
using awacast::ScopedCritSec;
using awacast::ScopedHandle;
using awacast::ScopedMediaType;
using awacast::ScopedMediaTypePtr;
using awacast::ScopedRegKey;
using awacast::ScopedVideoQueue;

// Freshly generated AwaCast DirectShow Filter CLSID (never reused from any third-party project)
// {7E4A91C2-5B83-4D6F-A219-8C3E61F04B2D}
static const GUID CLSID_AwaCastVirtualCam = {
    0x7e4a91c2, 0x5b83, 0x4d6f, {0xa2, 0x19, 0x8c, 0x3e, 0x61, 0xf0, 0x4b, 0x2d}};
static constexpr wchar_t kClsidStr[] = L"{7E4A91C2-5B83-4D6F-A219-8C3E61F04B2D}";
static constexpr wchar_t kFriendlyName[] = L"AwaCast Virtual Camera";

// MEDIASUBTYPE_I420: {30323449-0000-0010-8000-00AA00389B71}
static const GUID kSubtypeI420 = {
    0x30323449, 0x0000, 0x0010, {0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71}};

static constexpr uint32_t kMinVideoDim = 16u;
static constexpr uint32_t kMaxVideoDim = 16384u;
static constexpr uint64_t kDefaultInterval100ns = 333333ULL;  // ~30 fps
static constexpr uint64_t kMinInterval100ns = 41666ULL;       // ~240 fps
static constexpr uint64_t kMaxInterval100ns = 10000000ULL;    // 1 fps
static constexpr uint64_t kReopenThrottle100ns = 1500000ULL;  // 150 ms
static constexpr uint32_t kMaxStaleReadsBeforeReopen = 90u;

static HINSTANCE g_hInstance = nullptr;
static std::atomic<long> g_dllLocks{0};

static bool VideoDimsValid(uint32_t w, uint32_t h) noexcept {
    return w >= kMinVideoDim && h >= kMinVideoDim && w <= kMaxVideoDim && h <= kMaxVideoDim &&
           (w & 1u) == 0u && (h & 1u) == 0u;
}

static uint64_t ClampFrameInterval(uint64_t interval_100ns) noexcept {
    if (interval_100ns == 0) return kDefaultInterval100ns;
    if (interval_100ns < kMinInterval100ns) return kMinInterval100ns;
    if (interval_100ns > kMaxInterval100ns) return kMaxInterval100ns;
    return interval_100ns;
}

static bool ComputeSampleSize(enum target_format fmt, uint32_t w, uint32_t h,
                              uint32_t *out_bytes) noexcept {
    if (!out_bytes || !VideoDimsValid(w, h)) return false;
    const uint64_t pixels = static_cast<uint64_t>(w) * static_cast<uint64_t>(h);
    uint64_t bytes = 0;
    if (fmt == TARGET_FORMAT_YUY2) {
        bytes = pixels * 2ULL;
    } else if (fmt == TARGET_FORMAT_NV12 || fmt == TARGET_FORMAT_I420) {
        bytes = pixels + (pixels / 2ULL);
    } else {
        return false;
    }
    if (bytes == 0 || bytes > static_cast<uint64_t>(LONG_MAX)) {
        return false;
    }
    *out_bytes = static_cast<uint32_t>(bytes);
    return true;
}

static ScopedMediaTypePtr BuildVideoMediaType(const GUID &subtype, uint32_t w, uint32_t h,
                                              uint64_t interval_100ns) noexcept {
    enum target_format fmt = TARGET_FORMAT_NV12;
    DWORD fourcc = MAKEFOURCC('N', 'V', '1', '2');
    WORD bpp = 12;
    if (IsEqualGUID(subtype, kSubtypeI420)) {
        fmt = TARGET_FORMAT_I420;
        fourcc = MAKEFOURCC('I', '4', '2', '0');
        bpp = 12;
    } else if (IsEqualGUID(subtype, MEDIASUBTYPE_YUY2)) {
        fmt = TARGET_FORMAT_YUY2;
        fourcc = MAKEFOURCC('Y', 'U', 'Y', '2');
        bpp = 16;
    } else if (!IsEqualGUID(subtype, MEDIASUBTYPE_NV12)) {
        return {};
    }

    uint32_t sample_size = 0;
    if (!ComputeSampleSize(fmt, w, h, &sample_size)) {
        return {};
    }
    const uint64_t clamped_iv = ClampFrameInterval(interval_100ns);

    auto *pmt = static_cast<AM_MEDIA_TYPE *>(CoTaskMemAlloc(sizeof(AM_MEDIA_TYPE)));
    if (!pmt) return {};
    std::memset(pmt, 0, sizeof(AM_MEDIA_TYPE));
    ScopedMediaTypePtr mt(pmt);

    auto *vih = static_cast<VIDEOINFOHEADER *>(CoTaskMemAlloc(sizeof(VIDEOINFOHEADER)));
    if (!vih) return {};
    std::memset(vih, 0, sizeof(VIDEOINFOHEADER));

    const uint64_t bitrate_u64 =
        (static_cast<uint64_t>(sample_size) * 8ULL * 10000000ULL) / clamped_iv;
    const DWORD bitrate = (bitrate_u64 > UINT32_MAX) ? UINT32_MAX : static_cast<DWORD>(bitrate_u64);

    vih->rcSource = {0, 0, static_cast<LONG>(w), static_cast<LONG>(h)};
    vih->rcTarget = {0, 0, static_cast<LONG>(w), static_cast<LONG>(h)};
    vih->AvgTimePerFrame = static_cast<REFERENCE_TIME>(clamped_iv);
    vih->dwBitRate = bitrate;
    vih->bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    vih->bmiHeader.biWidth = static_cast<LONG>(w);
    vih->bmiHeader.biHeight = static_cast<LONG>(h);
    vih->bmiHeader.biPlanes = 1;
    vih->bmiHeader.biBitCount = bpp;
    vih->bmiHeader.biCompression = fourcc;
    vih->bmiHeader.biSizeImage = sample_size;

    mt->majortype = MEDIATYPE_Video;
    mt->subtype = subtype;
    mt->bFixedSizeSamples = TRUE;
    mt->bTemporalCompression = FALSE;
    mt->lSampleSize = sample_size;
    mt->formattype = FORMAT_VideoInfo;
    mt->cbFormat = sizeof(VIDEOINFOHEADER);
    mt->pbFormat = reinterpret_cast<BYTE *>(vih);
    return mt;
}

static void FillStandbyFrame(enum target_format fmt, uint8_t *dst, uint32_t w, uint32_t h) noexcept {
    if (!dst || !VideoDimsValid(w, h)) return;
    const size_t y_size = static_cast<size_t>(w) * static_cast<size_t>(h);
    if (fmt == TARGET_FORMAT_YUY2) {
        uint8_t *p = dst;
        const size_t pairs = y_size / 2;
        for (size_t i = 0; i < pairs; ++i) {
            p[0] = 16;
            p[1] = 128;
            p[2] = 16;
            p[3] = 128;
            p += 4;
        }
    } else {
        std::memset(dst, 16, y_size);
        std::memset(dst + y_size, 128, y_size / 2);
    }
}

class AwaCastFilter;
class AwaCastOutputPin;

class EnumMediaTypesImpl final : public IEnumMediaTypes {
public:
    explicit EnumMediaTypesImpl(std::vector<ScopedMediaTypePtr> types, size_t idx = 0)
        : ref_(1), types_(std::move(types)), index_(idx) {
        g_dllLocks.fetch_add(1, std::memory_order_relaxed);
    }
    ~EnumMediaTypesImpl() { g_dllLocks.fetch_sub(1, std::memory_order_acq_rel); }

    STDMETHODIMP QueryInterface(REFIID riid, void **ppv) override {
        if (!ppv) return E_POINTER;
        if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IEnumMediaTypes)) {
            *ppv = static_cast<IEnumMediaTypes *>(this);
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
    STDMETHODIMP Next(ULONG cMediaTypes, AM_MEDIA_TYPE **ppMediaTypes, ULONG *pcFetched) override {
        if (!ppMediaTypes) return E_POINTER;
        if (cMediaTypes > 1 && !pcFetched) return E_INVALIDARG;
        if (pcFetched) *pcFetched = 0;
        for (ULONG i = 0; i < cMediaTypes; ++i) {
            ppMediaTypes[i] = nullptr;
        }

        ScopedCritSec lk(cs_);
        const size_t start_index = index_;
        ULONG fetched = 0;
        while (fetched < cMediaTypes && index_ < types_.size()) {
            ScopedMediaTypePtr copy;
            HRESULT hr = ScopedMediaTypePtr::CloneFrom(types_[index_].Get(), &copy);
            if (FAILED(hr)) {
                for (ULONG j = 0; j < fetched; ++j) {
                    DeleteMediaTypePtr(ppMediaTypes[j]);
                    ppMediaTypes[j] = nullptr;
                }
                index_ = start_index;
                return hr;
            }
            ppMediaTypes[fetched++] = copy.Detach();
            ++index_;
        }
        if (pcFetched) *pcFetched = fetched;
        return (fetched == cMediaTypes) ? S_OK : S_FALSE;
    }
    STDMETHODIMP Skip(ULONG cMediaTypes) override {
        ScopedCritSec lk(cs_);
        const size_t remaining = (index_ < types_.size()) ? (types_.size() - index_) : 0;
        if (static_cast<size_t>(cMediaTypes) > remaining) {
            index_ = types_.size();
            return S_FALSE;
        }
        index_ += static_cast<size_t>(cMediaTypes);
        return S_OK;
    }
    STDMETHODIMP Reset() override {
        ScopedCritSec lk(cs_);
        index_ = 0;
        return S_OK;
    }
    STDMETHODIMP Clone(IEnumMediaTypes **ppEnum) override {
        if (!ppEnum) return E_POINTER;
        *ppEnum = nullptr;

        ScopedCritSec lk(cs_);
        std::vector<ScopedMediaTypePtr> dup;
        dup.reserve(types_.size());
        for (const auto &mt : types_) {
            ScopedMediaTypePtr copy;
            HRESULT hr = ScopedMediaTypePtr::CloneFrom(mt.Get(), &copy);
            if (FAILED(hr)) return hr;
            dup.push_back(std::move(copy));
        }
        const size_t cur_idx = index_;
        lk.Unlock();

        auto *cloned = new (std::nothrow) EnumMediaTypesImpl(std::move(dup), cur_idx);
        if (!cloned) return E_OUTOFMEMORY;
        *ppEnum = cloned;
        return S_OK;
    }

private:
    std::atomic<long> ref_;
    CritSec cs_;
    std::vector<ScopedMediaTypePtr> types_;
    size_t index_;
};

class EnumPinsImpl final : public IEnumPins {
public:
    EnumPinsImpl(IPin *pin, size_t idx = 0)
        : ref_(1), pin_(ComPtr<IPin>::CopyFrom(pin)), index_(idx) {
        g_dllLocks.fetch_add(1, std::memory_order_relaxed);
    }
    ~EnumPinsImpl() { g_dllLocks.fetch_sub(1, std::memory_order_acq_rel); }

    STDMETHODIMP QueryInterface(REFIID riid, void **ppv) override {
        if (!ppv) return E_POINTER;
        if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IEnumPins)) {
            *ppv = static_cast<IEnumPins *>(this);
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
    STDMETHODIMP Next(ULONG cPins, IPin **ppPins, ULONG *pcFetched) override {
        if (!ppPins) return E_POINTER;
        if (cPins > 1 && !pcFetched) return E_INVALIDARG;
        if (pcFetched) *pcFetched = 0;
        for (ULONG i = 0; i < cPins; ++i) {
            ppPins[i] = nullptr;
        }

        ScopedCritSec lk(cs_);
        ULONG fetched = 0;
        if (cPins > 0 && index_ == 0 && pin_) {
            pin_.CopyTo(&ppPins[0]);
            fetched = 1;
            index_ = 1;
        }
        if (pcFetched) *pcFetched = fetched;
        return (fetched == cPins) ? S_OK : S_FALSE;
    }
    STDMETHODIMP Skip(ULONG cPins) override {
        ScopedCritSec lk(cs_);
        const size_t total = pin_ ? 1u : 0u;
        const size_t remaining = (index_ < total) ? (total - index_) : 0u;
        if (static_cast<size_t>(cPins) > remaining) {
            index_ = total;
            return S_FALSE;
        }
        index_ += static_cast<size_t>(cPins);
        return S_OK;
    }
    STDMETHODIMP Reset() override {
        ScopedCritSec lk(cs_);
        index_ = 0;
        return S_OK;
    }
    STDMETHODIMP Clone(IEnumPins **ppEnum) override {
        if (!ppEnum) return E_POINTER;
        *ppEnum = nullptr;
        ScopedCritSec lk(cs_);
        ComPtr<IPin> pin_copy = pin_;
        const size_t cur_idx = index_;
        lk.Unlock();

        auto *cloned = new (std::nothrow) EnumPinsImpl(pin_copy.Get(), cur_idx);
        if (!cloned) return E_OUTOFMEMORY;
        *ppEnum = cloned;
        return S_OK;
    }

private:
    std::atomic<long> ref_;
    CritSec cs_;
    ComPtr<IPin> pin_;
    size_t index_;
};

class AwaCastOutputPin final : public IPin, public IAMStreamConfig, public IKsPropertySet {
public:
    explicit AwaCastOutputPin(AwaCastFilter *filter);
    ~AwaCastOutputPin();

    HRESULT Initialize();
    CritSec &TransitionLock() noexcept { return transition_cs_; }
    bool IsStreamingThread() const noexcept {
        const DWORD tid = stream_thread_id_.load(std::memory_order_acquire);
        return tid != 0 && tid == GetCurrentThreadId();
    }
    void SignalStopAsync() noexcept {
        if (stop_event_) {
            SetEvent(stop_event_.Get());
        }
    }
    HRESULT StartStreamingLocked();
    void StopStreamingLocked();

    // IUnknown
    STDMETHODIMP QueryInterface(REFIID riid, void **ppv) override;
    STDMETHODIMP_(ULONG) AddRef() override;
    STDMETHODIMP_(ULONG) Release() override;

    // IPin
    STDMETHODIMP Connect(IPin *pReceivePin, const AM_MEDIA_TYPE *pmt) override;
    STDMETHODIMP ReceiveConnection(IPin *, const AM_MEDIA_TYPE *) override { return E_UNEXPECTED; }
    STDMETHODIMP Disconnect() override;
    STDMETHODIMP ConnectedTo(IPin **pPin) override;
    STDMETHODIMP ConnectionMediaType(AM_MEDIA_TYPE *pmt) override;
    STDMETHODIMP QueryPinInfo(PIN_INFO *pInfo) override;
    STDMETHODIMP QueryDirection(PIN_DIRECTION *pPinDir) override {
        if (!pPinDir) return E_POINTER;
        *pPinDir = PINDIR_OUTPUT;
        return S_OK;
    }
    STDMETHODIMP QueryId(LPWSTR *Id) override;
    STDMETHODIMP QueryAccept(const AM_MEDIA_TYPE *pmt) override;
    STDMETHODIMP EnumMediaTypes(IEnumMediaTypes **ppEnum) override;
    STDMETHODIMP QueryInternalConnections(IPin **, ULONG *) override { return E_NOTIMPL; }
    STDMETHODIMP EndOfStream() override { return S_OK; }
    STDMETHODIMP BeginFlush() override { return S_OK; }
    STDMETHODIMP EndFlush() override { return S_OK; }
    STDMETHODIMP NewSegment(REFERENCE_TIME, REFERENCE_TIME, double) override { return S_OK; }

    // IAMStreamConfig
    STDMETHODIMP SetFormat(AM_MEDIA_TYPE *pmt) override;
    STDMETHODIMP GetFormat(AM_MEDIA_TYPE **ppmt) override;
    STDMETHODIMP GetNumberOfCapabilities(int *piCount, int *piSize) override;
    STDMETHODIMP GetStreamCaps(int iIndex, AM_MEDIA_TYPE **ppmt, BYTE *pSCC) override;

    // IKsPropertySet
    STDMETHODIMP Set(REFGUID, DWORD, LPVOID, DWORD, LPVOID, DWORD) override { return E_NOTIMPL; }
    STDMETHODIMP Get(REFGUID guidPropSet, DWORD dwPropID, LPVOID, DWORD, LPVOID pPropData,
                     DWORD cbPropData, DWORD *pcbReturned) override {
        if (!IsEqualGUID(guidPropSet, AMPROPSETID_Pin)) return E_PROP_SET_UNSUPPORTED;
        if (dwPropID != AMPROPERTY_PIN_CATEGORY) return E_PROP_ID_UNSUPPORTED;
        if (!pPropData && !pcbReturned) return E_POINTER;
        if (pcbReturned) *pcbReturned = sizeof(GUID);
        if (!pPropData) return S_OK;
        if (cbPropData < sizeof(GUID)) return E_UNEXPECTED;
        *static_cast<GUID *>(pPropData) = PIN_CATEGORY_CAPTURE;
        return S_OK;
    }
    STDMETHODIMP QuerySupported(REFGUID guidPropSet, DWORD dwPropID, DWORD *pTypeSupport) override {
        if (!IsEqualGUID(guidPropSet, AMPROPSETID_Pin)) return E_PROP_SET_UNSUPPORTED;
        if (dwPropID != AMPROPERTY_PIN_CATEGORY) return E_PROP_ID_UNSUPPORTED;
        if (pTypeSupport) *pTypeSupport = KSPROPERTY_SUPPORT_GET;
        return S_OK;
    }

private:
    struct StreamContext {
        AwaCastFilter *filter = nullptr;
        ComPtr<IMemInputPin> mem_input;
        ComPtr<IMemAllocator> allocator;
        HANDLE stop_event = nullptr;
        enum target_format dst_fmt = TARGET_FORMAT_NV12;
        uint32_t dst_cx = 1280;
        uint32_t dst_cy = 720;
        uint64_t interval = kDefaultInterval100ns;
    };

    static DWORD WINAPI ThreadProc(LPVOID param);
    static void RunStreamLoop(const StreamContext &ctx);
    void RefreshPreferredInfo(uint32_t *out_cx = nullptr, uint32_t *out_cy = nullptr,
                              uint64_t *out_iv = nullptr);
    std::vector<ScopedMediaTypePtr> BuildSupportedTypes();
    bool ExtractFormat(const AM_MEDIA_TYPE *pmt, uint64_t fallback_interval,
                       enum target_format *fmt, uint32_t *w, uint32_t *h,
                       uint64_t *interval) const noexcept;

    AwaCastFilter *filter_;
    // Lock hierarchy: transition_cs_ -> filter_->state_cs_ -> pin_->cs_ (never held across COM/wait calls).
    CritSec transition_cs_;
    CritSec cs_;
    ComPtr<IPin> connected_;
    ComPtr<IMemInputPin> mem_input_;
    ComPtr<IMemAllocator> allocator_;
    ScopedMediaType current_mt_;
    bool connecting_ = false;
    bool format_explicitly_set_ = false;

    uint32_t pref_cx_ = 1280;
    uint32_t pref_cy_ = 720;
    uint64_t pref_interval_ = kDefaultInterval100ns;

    ScopedHandle thread_;
    ScopedHandle stop_event_;
    std::atomic<DWORD> stream_thread_id_{0};
};

class AwaCastFilter final : public IBaseFilter, public IAMFilterMiscFlags {
public:
    static HRESULT CreateInstance(ComPtr<AwaCastFilter> *out) {
        if (!out) return E_POINTER;
        out->Reset();
        auto *raw = new (std::nothrow) AwaCastFilter();
        if (!raw) return E_OUTOFMEMORY;
        ComPtr<AwaCastFilter> filter = ComPtr<AwaCastFilter>::Attach(raw);
        HRESULT hr = filter->Initialize();
        if (FAILED(hr)) return hr;
        *out = std::move(filter);
        return S_OK;
    }

    ~AwaCastFilter() {
        Stop();
        pin_.reset();
        clock_.Reset();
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

    bool IsStopped() noexcept {
        ScopedCritSec lk(state_cs_);
        return state_ == State_Stopped;
    }

    STDMETHODIMP QueryInterface(REFIID riid, void **ppv) override {
        if (!ppv) return E_POINTER;
        if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IPersist) ||
            IsEqualIID(riid, IID_IMediaFilter) || IsEqualIID(riid, IID_IBaseFilter)) {
            *ppv = static_cast<IBaseFilter *>(this);
            AddRef();
            return S_OK;
        }
        if (IsEqualIID(riid, IID_IAMFilterMiscFlags)) {
            *ppv = static_cast<IAMFilterMiscFlags *>(this);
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

    // IPersist
    STDMETHODIMP GetClassID(CLSID *pClassID) override {
        if (!pClassID) return E_POINTER;
        *pClassID = CLSID_AwaCastVirtualCam;
        return S_OK;
    }

    // IMediaFilter
    STDMETHODIMP Stop() override {
        if (!pin_) {
            ScopedCritSec lk(state_cs_);
            state_ = State_Stopped;
            return S_OK;
        }
        // Re-entrant Stop() from inside downstream IMemInputPin::Receive() must never self-join.
        if (pin_->IsStreamingThread()) {
            {
                ScopedCritSec lk(state_cs_);
                state_ = State_Stopped;
            }
            pin_->SignalStopAsync();
            return S_OK;
        }

        ScopedCritSec trans_lk(pin_->TransitionLock());
        {
            ScopedCritSec state_lk(state_cs_);
            state_ = State_Stopped;
        }
        pin_->StopStreamingLocked();
        return S_OK;
    }
    STDMETHODIMP Pause() override {
        if (!pin_) return E_UNEXPECTED;
        ScopedCritSec trans_lk(pin_->TransitionLock());
        bool was_stopped = false;
        {
            ScopedCritSec state_lk(state_cs_);
            was_stopped = (state_ == State_Stopped);
        }
        if (was_stopped) {
            HRESULT hr = pin_->StartStreamingLocked();
            if (FAILED(hr)) return hr;
        }
        {
            ScopedCritSec state_lk(state_cs_);
            state_ = State_Paused;
        }
        return S_OK;
    }
    STDMETHODIMP Run(REFERENCE_TIME) override {
        if (!pin_) return E_UNEXPECTED;
        ScopedCritSec trans_lk(pin_->TransitionLock());
        bool was_stopped = false;
        {
            ScopedCritSec state_lk(state_cs_);
            was_stopped = (state_ == State_Stopped);
        }
        if (was_stopped) {
            HRESULT hr = pin_->StartStreamingLocked();
            if (FAILED(hr)) return hr;
        }
        {
            ScopedCritSec state_lk(state_cs_);
            state_ = State_Running;
        }
        return S_OK;
    }
    STDMETHODIMP GetState(DWORD, FILTER_STATE *State) override {
        if (!State) return E_POINTER;
        ScopedCritSec lk(state_cs_);
        *State = state_;
        return (state_ == State_Paused) ? VFW_S_CANT_CUE : S_OK;
    }
    STDMETHODIMP SetSyncSource(IReferenceClock *pClock) override {
        ComPtr<IReferenceClock> next = ComPtr<IReferenceClock>::CopyFrom(pClock);
        ComPtr<IReferenceClock> prev;
        {
            ScopedCritSec lk(state_cs_);
            prev.Swap(clock_);
            clock_.Swap(next);
        }
        return S_OK;
    }
    STDMETHODIMP GetSyncSource(IReferenceClock **pClock) override {
        if (!pClock) return E_POINTER;
        ScopedCritSec lk(state_cs_);
        return clock_.CopyTo(pClock);
    }

    // IBaseFilter
    STDMETHODIMP EnumPins(IEnumPins **ppEnum) override {
        if (!ppEnum) return E_POINTER;
        *ppEnum = nullptr;
        if (!pin_) return E_UNEXPECTED;
        auto *en = new (std::nothrow) EnumPinsImpl(pin_.get());
        if (!en) return E_OUTOFMEMORY;
        *ppEnum = en;
        return S_OK;
    }
    STDMETHODIMP FindPin(LPCWSTR Id, IPin **ppPin) override {
        if (!ppPin) return E_POINTER;
        *ppPin = nullptr;
        if (pin_ && Id && wcscmp(Id, L"Output") == 0) {
            pin_->AddRef();
            *ppPin = pin_.get();
            return S_OK;
        }
        return VFW_E_NOT_FOUND;
    }
    STDMETHODIMP QueryFilterInfo(FILTER_INFO *pInfo) override {
        if (!pInfo) return E_POINTER;
        ScopedCritSec lk(state_cs_);
        StringCchCopyW(pInfo->achName, MAX_FILTER_NAME, name_.c_str());
        pInfo->pGraph = graph_;
        if (graph_) graph_->AddRef();
        return S_OK;
    }
    STDMETHODIMP JoinFilterGraph(IFilterGraph *pGraph, LPCWSTR pName) override {
        ScopedCritSec lk(state_cs_);
        graph_ = pGraph;
        name_ = (pName && pName[0]) ? pName : kFriendlyName;
        return S_OK;
    }
    STDMETHODIMP QueryVendorInfo(LPWSTR *pVendorInfo) override {
        if (!pVendorInfo) return E_POINTER;
        *pVendorInfo = nullptr;
        return E_NOTIMPL;
    }

    // IAMFilterMiscFlags
    STDMETHODIMP_(ULONG) GetMiscFlags() override { return AM_FILTER_MISC_FLAGS_IS_SOURCE; }

private:
    AwaCastFilter() : ref_(1), state_(State_Stopped) {
        g_dllLocks.fetch_add(1, std::memory_order_relaxed);
    }

    HRESULT Initialize() {
        auto *p = new (std::nothrow) AwaCastOutputPin(this);
        if (!p) return E_OUTOFMEMORY;
        pin_.reset(p);
        return pin_->Initialize();
    }

    std::atomic<long> ref_;
    CritSec state_cs_;
    FILTER_STATE state_;
    ComPtr<IReferenceClock> clock_;
    IFilterGraph *graph_ = nullptr; // Weak ref per DirectShow specification (graph owns filter)
    std::wstring name_ = kFriendlyName;
    std::unique_ptr<AwaCastOutputPin> pin_;
};

AwaCastOutputPin::AwaCastOutputPin(AwaCastFilter *filter) : filter_(filter) {}

HRESULT AwaCastOutputPin::Initialize() {
    stop_event_.Reset(CreateEventW(nullptr, TRUE, FALSE, nullptr));
    if (!stop_event_) {
        return HRESULT_FROM_WIN32(GetLastError());
    }
    uint32_t cx = 1280;
    uint32_t cy = 720;
    uint64_t iv = kDefaultInterval100ns;
    RefreshPreferredInfo(&cx, &cy, &iv);
    ScopedMediaTypePtr def = BuildVideoMediaType(MEDIASUBTYPE_NV12, cx, cy, iv);
    if (!def) return E_OUTOFMEMORY;
    ScopedCritSec lk(cs_);
    return current_mt_.CopyFrom(def.Get());
}

AwaCastOutputPin::~AwaCastOutputPin() {
    if (!IsStreamingThread()) {
        ScopedCritSec trans_lk(transition_cs_);
        StopStreamingLocked();
    } else {
        SignalStopAsync();
        thread_.Reset();
    }
    ComPtr<IMemAllocator> alloc;
    ComPtr<IMemInputPin> mip;
    ComPtr<IPin> conn;
    {
        ScopedCritSec lk(cs_);
        alloc.Swap(allocator_);
        mip.Swap(mem_input_);
        conn.Swap(connected_);
        current_mt_.Reset();
    }
    if (alloc) {
        alloc->Decommit();
    }
}

STDMETHODIMP AwaCastOutputPin::QueryInterface(REFIID riid, void **ppv) {
    if (!ppv) return E_POINTER;
    if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IPin)) {
        *ppv = static_cast<IPin *>(this);
        AddRef();
        return S_OK;
    }
    if (IsEqualIID(riid, IID_IAMStreamConfig)) {
        *ppv = static_cast<IAMStreamConfig *>(this);
        AddRef();
        return S_OK;
    }
    if (IsEqualIID(riid, IID_IKsPropertySet)) {
        *ppv = static_cast<IKsPropertySet *>(this);
        AddRef();
        return S_OK;
    }
    *ppv = nullptr;
    return E_NOINTERFACE;
}

STDMETHODIMP_(ULONG) AwaCastOutputPin::AddRef() { return filter_->AddRef(); }
STDMETHODIMP_(ULONG) AwaCastOutputPin::Release() { return filter_->Release(); }

void AwaCastOutputPin::RefreshPreferredInfo(uint32_t *out_cx, uint32_t *out_cy, uint64_t *out_iv) {
    uint32_t cx = 0;
    uint32_t cy = 0;
    uint64_t iv = 0;
    bool got_shm = false;

    ScopedVideoQueue vq(video_queue_open());
    if (vq) {
        if (video_queue_state(vq.Get()) == SHARED_QUEUE_STATE_READY) {
            video_queue_get_info(vq.Get(), &cx, &cy, &iv);
            if (VideoDimsValid(cx, cy)) {
                iv = ClampFrameInterval(iv);
                got_shm = true;
            }
        }
    }

    ScopedCritSec lk(cs_);
    if (got_shm) {
        pref_cx_ = cx;
        pref_cy_ = cy;
        pref_interval_ = iv;
    }
    if (out_cx) *out_cx = pref_cx_;
    if (out_cy) *out_cy = pref_cy_;
    if (out_iv) *out_iv = pref_interval_;
}

bool AwaCastOutputPin::ExtractFormat(const AM_MEDIA_TYPE *pmt, uint64_t fallback_interval,
                                     enum target_format *fmt, uint32_t *w, uint32_t *h,
                                     uint64_t *interval) const noexcept {
    if (!pmt || !IsEqualGUID(pmt->majortype, MEDIATYPE_Video) || !pmt->pbFormat) return false;
    enum target_format f;
    if (IsEqualGUID(pmt->subtype, MEDIASUBTYPE_NV12)) {
        f = TARGET_FORMAT_NV12;
    } else if (IsEqualGUID(pmt->subtype, kSubtypeI420)) {
        f = TARGET_FORMAT_I420;
    } else if (IsEqualGUID(pmt->subtype, MEDIASUBTYPE_YUY2)) {
        f = TARGET_FORMAT_YUY2;
    } else {
        return false;
    }
    const BITMAPINFOHEADER *bih = nullptr;
    uint64_t iv = ClampFrameInterval(fallback_interval);
    if (IsEqualGUID(pmt->formattype, FORMAT_VideoInfo) && pmt->cbFormat >= sizeof(VIDEOINFOHEADER)) {
        auto *vih = reinterpret_cast<const VIDEOINFOHEADER *>(pmt->pbFormat);
        bih = &vih->bmiHeader;
        if (vih->AvgTimePerFrame > 0) {
            iv = ClampFrameInterval(static_cast<uint64_t>(vih->AvgTimePerFrame));
        }
    } else if (IsEqualGUID(pmt->formattype, FORMAT_VideoInfo2) &&
               pmt->cbFormat >= sizeof(VIDEOINFOHEADER2)) {
        auto *vih2 = reinterpret_cast<const VIDEOINFOHEADER2 *>(pmt->pbFormat);
        bih = &vih2->bmiHeader;
        if (vih2->AvgTimePerFrame > 0) {
            iv = ClampFrameInterval(static_cast<uint64_t>(vih2->AvgTimePerFrame));
        }
    } else {
        return false;
    }

    const int64_t bw = static_cast<int64_t>(bih->biWidth);
    const int64_t bh_raw = static_cast<int64_t>(bih->biHeight);
    const int64_t bh = (bh_raw < 0) ? -bh_raw : bh_raw;
    if (bw < static_cast<int64_t>(kMinVideoDim) || bh < static_cast<int64_t>(kMinVideoDim) ||
        bw > static_cast<int64_t>(kMaxVideoDim) || bh > static_cast<int64_t>(kMaxVideoDim) ||
        (bw & 1) != 0 || (bh & 1) != 0) {
        return false;
    }

    if (fmt) *fmt = f;
    if (w) *w = static_cast<uint32_t>(bw);
    if (h) *h = static_cast<uint32_t>(bh);
    if (interval) *interval = iv;
    return true;
}

std::vector<ScopedMediaTypePtr> AwaCastOutputPin::BuildSupportedTypes() {
    uint32_t cx = 1280;
    uint32_t cy = 720;
    uint64_t iv = kDefaultInterval100ns;
    RefreshPreferredInfo(&cx, &cy, &iv);

    std::vector<ScopedMediaTypePtr> list;
    list.reserve(3);
    const GUID subtypes[3] = {MEDIASUBTYPE_NV12, kSubtypeI420, MEDIASUBTYPE_YUY2};
    for (const auto &st : subtypes) {
        ScopedMediaTypePtr mt = BuildVideoMediaType(st, cx, cy, iv);
        if (mt) {
            list.push_back(std::move(mt));
        }
    }
    return list;
}

STDMETHODIMP AwaCastOutputPin::QueryAccept(const AM_MEDIA_TYPE *pmt) {
    uint64_t iv = kDefaultInterval100ns;
    {
        ScopedCritSec lk(cs_);
        iv = pref_interval_;
    }
    return ExtractFormat(pmt, iv, nullptr, nullptr, nullptr, nullptr) ? S_OK : S_FALSE;
}

STDMETHODIMP AwaCastOutputPin::EnumMediaTypes(IEnumMediaTypes **ppEnum) {
    if (!ppEnum) return E_POINTER;
    *ppEnum = nullptr;
    auto *en = new (std::nothrow) EnumMediaTypesImpl(BuildSupportedTypes());
    if (!en) return E_OUTOFMEMORY;
    *ppEnum = en;
    return S_OK;
}

STDMETHODIMP AwaCastOutputPin::Connect(IPin *pReceivePin, const AM_MEDIA_TYPE *pmt) {
    if (!pReceivePin) return E_POINTER;

    uint64_t fallback_iv = kDefaultInterval100ns;
    ScopedMediaTypePtr preferred_mt;
    {
        ScopedCritSec lk(cs_);
        if (connected_ || connecting_) return VFW_E_ALREADY_CONNECTED;
        connecting_ = true;
        fallback_iv = pref_interval_;
        if (!pmt && format_explicitly_set_ && current_mt_.IsValid()) {
            (void)ScopedMediaTypePtr::CloneFrom(current_mt_.Get(), &preferred_mt);
        }
    }

    struct ConnectingResetGuard {
        CritSec &cs;
        bool &flag;
        ~ConnectingResetGuard() noexcept {
            ScopedCritSec lk(cs);
            flag = false;
        }
    } guard{cs_, connecting_};

    if (pmt && !IsEqualGUID(pmt->majortype, GUID_NULL) &&
        !IsEqualGUID(pmt->majortype, MEDIATYPE_Video)) {
        return VFW_E_TYPE_NOT_ACCEPTED;
    }

    std::vector<ScopedMediaTypePtr> candidates;
    if (pmt && ExtractFormat(pmt, fallback_iv, nullptr, nullptr, nullptr, nullptr)) {
        ScopedMediaTypePtr copy;
        if (SUCCEEDED(ScopedMediaTypePtr::CloneFrom(pmt, &copy))) {
            candidates.push_back(std::move(copy));
        }
    } else if (preferred_mt) {
        candidates.push_back(std::move(preferred_mt));
    }
    for (auto &m : BuildSupportedTypes()) {
        if (!pmt || IsEqualGUID(pmt->subtype, GUID_NULL) ||
            IsEqualGUID(pmt->subtype, m->subtype)) {
            candidates.push_back(std::move(m));
        }
    }

    HRESULT hr = VFW_E_NO_ACCEPTABLE_TYPES;
    for (const auto &cand : candidates) {
        if (!cand) continue;
        enum target_format fmt = TARGET_FORMAT_NV12;
        uint32_t w = 0;
        uint32_t h = 0;
        uint32_t sample_size = 0;
        if (!ExtractFormat(cand.Get(), fallback_iv, &fmt, &w, &h, nullptr) ||
            !ComputeSampleSize(fmt, w, h, &sample_size)) {
            continue;
        }

        // Downstream ReceiveConnection may re-enter this pin; hold ZERO locks here.
        if (FAILED(pReceivePin->ReceiveConnection(this, cand.Get()))) {
            continue;
        }

        ComPtr<IMemInputPin> mip;
        if (SUCCEEDED(pReceivePin->QueryInterface(IID_IMemInputPin, mip.PutVoid())) && mip) {
            ComPtr<IMemAllocator> alloc;
            if (FAILED(mip->GetAllocator(alloc.Put())) || !alloc) {
                CoCreateInstance(CLSID_MemoryAllocator, nullptr, CLSCTX_INPROC_SERVER,
                                 IID_IMemAllocator, alloc.PutVoid());
            }
            if (alloc) {
                ALLOCATOR_PROPERTIES req{}, actual{};
                req.cBuffers = 2;
                req.cbBuffer = static_cast<long>(sample_size);
                req.cbAlign = 1;
                if (SUCCEEDED(alloc->SetProperties(&req, &actual)) &&
                    actual.cbBuffer >= req.cbBuffer &&
                    SUCCEEDED(mip->NotifyAllocator(alloc.Get(), FALSE))) {
                    ScopedMediaType accepted_mt;
                    if (SUCCEEDED(accepted_mt.CopyFrom(cand.Get()))) {
                        ScopedCritSec lk(cs_);
                        current_mt_ = std::move(accepted_mt);
                        connected_ = ComPtr<IPin>::CopyFrom(pReceivePin);
                        mem_input_ = std::move(mip);
                        allocator_ = std::move(alloc);
                        hr = S_OK;
                        break;
                    }
                }
            }
        }
        pReceivePin->Disconnect();
    }
    return hr;
}

STDMETHODIMP AwaCastOutputPin::Disconnect() {
    if (IsStreamingThread()) {
        return VFW_E_NOT_STOPPED;
    }

    ScopedCritSec trans_lk(transition_cs_);
    StopStreamingLocked();

    ComPtr<IMemAllocator> alloc;
    ComPtr<IMemInputPin> mip;
    ComPtr<IPin> conn;
    {
        ScopedCritSec lk(cs_);
        alloc.Swap(allocator_);
        mip.Swap(mem_input_);
        conn.Swap(connected_);
    }
    trans_lk.Unlock();

    if (alloc) {
        alloc->Decommit();
    }
    return S_OK;
}

STDMETHODIMP AwaCastOutputPin::ConnectedTo(IPin **pPin) {
    if (!pPin) return E_POINTER;
    *pPin = nullptr;
    ScopedCritSec lk(cs_);
    if (!connected_) {
        return VFW_E_NOT_CONNECTED;
    }
    return connected_.CopyTo(pPin);
}

STDMETHODIMP AwaCastOutputPin::ConnectionMediaType(AM_MEDIA_TYPE *pmt) {
    if (!pmt) return E_POINTER;
    ScopedCritSec lk(cs_);
    if (!connected_ || !current_mt_.IsValid()) return VFW_E_NOT_CONNECTED;
    return current_mt_.CopyTo(pmt);
}

STDMETHODIMP AwaCastOutputPin::QueryPinInfo(PIN_INFO *pInfo) {
    if (!pInfo) return E_POINTER;
    pInfo->pFilter = filter_;
    filter_->AddRef();
    pInfo->dir = PINDIR_OUTPUT;
    StringCchCopyW(pInfo->achName, MAX_PIN_NAME, L"Output");
    return S_OK;
}

STDMETHODIMP AwaCastOutputPin::QueryId(LPWSTR *Id) {
    if (!Id) return E_POINTER;
    *Id = static_cast<LPWSTR>(CoTaskMemAlloc(sizeof(L"Output")));
    if (!*Id) return E_OUTOFMEMORY;
    std::memcpy(*Id, L"Output", sizeof(L"Output"));
    return S_OK;
}

STDMETHODIMP AwaCastOutputPin::SetFormat(AM_MEDIA_TYPE *pmt) {
    if (!filter_->IsStopped()) {
        return VFW_E_NOT_STOPPED;
    }
    if (!pmt) {
        uint32_t cx = 1280;
        uint32_t cy = 720;
        uint64_t iv = kDefaultInterval100ns;
        RefreshPreferredInfo(&cx, &cy, &iv);
        ScopedMediaTypePtr def = BuildVideoMediaType(MEDIASUBTYPE_NV12, cx, cy, iv);
        if (!def) return E_OUTOFMEMORY;
        ScopedCritSec lk(cs_);
        if (connected_) return VFW_E_ALREADY_CONNECTED;
        HRESULT hr = current_mt_.CopyFrom(def.Get());
        if (SUCCEEDED(hr)) {
            format_explicitly_set_ = false;
        }
        return hr;
    }

    uint64_t iv = kDefaultInterval100ns;
    {
        ScopedCritSec lk(cs_);
        iv = pref_interval_;
    }
    if (!ExtractFormat(pmt, iv, nullptr, nullptr, nullptr, nullptr)) {
        return VFW_E_TYPE_NOT_ACCEPTED;
    }

    ScopedCritSec lk(cs_);
    HRESULT hr = current_mt_.CopyFrom(pmt);
    if (SUCCEEDED(hr)) {
        format_explicitly_set_ = true;
    }
    return hr;
}

STDMETHODIMP AwaCastOutputPin::GetFormat(AM_MEDIA_TYPE **ppmt) {
    if (!ppmt) return E_POINTER;
    *ppmt = nullptr;

    bool should_refresh = false;
    {
        ScopedCritSec lk(cs_);
        should_refresh = (!connected_ && !format_explicitly_set_) || !current_mt_.IsValid();
    }
    if (should_refresh) {
        uint32_t cx = 1280;
        uint32_t cy = 720;
        uint64_t iv = kDefaultInterval100ns;
        RefreshPreferredInfo(&cx, &cy, &iv);
        ScopedMediaTypePtr mt = BuildVideoMediaType(MEDIASUBTYPE_NV12, cx, cy, iv);
        if (!mt) return E_OUTOFMEMORY;
        *ppmt = mt.Detach();
        return S_OK;
    }

    ScopedCritSec lk(cs_);
    return current_mt_.CloneAllocated(ppmt);
}

STDMETHODIMP AwaCastOutputPin::GetNumberOfCapabilities(int *piCount, int *piSize) {
    if (!piCount || !piSize) return E_POINTER;
    *piCount = 3;
    *piSize = sizeof(VIDEO_STREAM_CONFIG_CAPS);
    return S_OK;
}

STDMETHODIMP AwaCastOutputPin::GetStreamCaps(int iIndex, AM_MEDIA_TYPE **ppmt, BYTE *pSCC) {
    if (!ppmt || !pSCC) return E_POINTER;
    *ppmt = nullptr;
    if (iIndex < 0 || iIndex >= 3) return S_FALSE;

    uint32_t cx = 1280;
    uint32_t cy = 720;
    uint64_t iv = kDefaultInterval100ns;
    RefreshPreferredInfo(&cx, &cy, &iv);

    const GUID subtypes[3] = {MEDIASUBTYPE_NV12, kSubtypeI420, MEDIASUBTYPE_YUY2};
    ScopedMediaTypePtr mt = BuildVideoMediaType(subtypes[iIndex], cx, cy, iv);
    if (!mt) return E_OUTOFMEMORY;
    *ppmt = mt.Detach();

    auto *caps = reinterpret_cast<VIDEO_STREAM_CONFIG_CAPS *>(pSCC);
    std::memset(caps, 0, sizeof(VIDEO_STREAM_CONFIG_CAPS));
    caps->guid = FORMAT_VideoInfo;
    caps->InputSize = {static_cast<LONG>(cx), static_cast<LONG>(cy)};
    caps->MinCroppingSize = {320, 240};
    caps->MaxCroppingSize = {3840, 2160};
    caps->CropGranularityX = 4;
    caps->CropGranularityY = 4;
    caps->MinOutputSize = {320, 240};
    caps->MaxOutputSize = {3840, 2160};
    caps->OutputGranularityX = 4;
    caps->OutputGranularityY = 4;
    caps->MinFrameInterval = 83333;   // 120 fps
    caps->MaxFrameInterval = 1000000; // 10 fps
    return S_OK;
}

HRESULT AwaCastOutputPin::StartStreamingLocked() {
    if (!stop_event_) return E_UNEXPECTED;
    if (thread_) {
        // If a prior re-entrant Stop() signaled stop_event_ or the thread already exited,
        // join it cleanly before starting a new streaming thread.
        if (WaitForSingleObject(stop_event_.Get(), 0) != WAIT_TIMEOUT ||
            WaitForSingleObject(thread_.Get(), 0) != WAIT_TIMEOUT) {
            StopStreamingLocked();
        } else {
            return S_OK;
        }
    }

    auto ctx = std::unique_ptr<StreamContext>(new (std::nothrow) StreamContext());
    if (!ctx) return E_OUTOFMEMORY;

    {
        ScopedCritSec lk(cs_);
        if (!connected_ || !mem_input_ || !allocator_ || !current_mt_.IsValid()) {
            return S_OK;
        }
        ctx->filter = filter_;
        ctx->mem_input = mem_input_;
        ctx->allocator = allocator_;
        ctx->stop_event = stop_event_.Get();
        if (!ExtractFormat(current_mt_.Get(), pref_interval_, &ctx->dst_fmt, &ctx->dst_cx,
                           &ctx->dst_cy, &ctx->interval)) {
            return VFW_E_TYPE_NOT_ACCEPTED;
        }
    }

    ResetEvent(stop_event_.Get());
    HRESULT hr = ctx->allocator->Commit();
    if (FAILED(hr)) {
        return hr;
    }

    DWORD tid = 0;
    StreamContext *raw_ctx = ctx.release();
    HANDLE hThread =
        CreateThread(nullptr, 0, &AwaCastOutputPin::ThreadProc, raw_ctx, 0, &tid);
    if (!hThread) {
        DWORD err = GetLastError();
        raw_ctx->allocator->Decommit();
        delete raw_ctx;
        return HRESULT_FROM_WIN32(err);
    }
    stream_thread_id_.store(tid, std::memory_order_release);
    thread_.Reset(hThread);
    return S_OK;
}

void AwaCastOutputPin::StopStreamingLocked() {
    if (!thread_) return;
    if (IsStreamingThread()) {
        SignalStopAsync();
        return;
    }

    SignalStopAsync();
    ComPtr<IMemAllocator> alloc;
    {
        ScopedCritSec lk(cs_);
        alloc = allocator_;
    }
    if (alloc) {
        alloc->Decommit();
    }

    WaitForSingleObject(thread_.Get(), INFINITE);
    thread_.Reset();
    stream_thread_id_.store(0, std::memory_order_release);
}

DWORD WINAPI AwaCastOutputPin::ThreadProc(LPVOID param) {
    std::unique_ptr<StreamContext> ctx(static_cast<StreamContext *>(param));
    if (ctx) {
        RunStreamLoop(*ctx);
    }
    return 0;
}

void AwaCastOutputPin::RunStreamLoop(const StreamContext &ctx) {
    uint32_t req_size_u32 = 0;
    if (!ComputeSampleSize(ctx.dst_fmt, ctx.dst_cx, ctx.dst_cy, &req_size_u32)) {
        return;
    }
    const long req_size = static_cast<long>(req_size_u32);
    const uint64_t interval = ClampFrameInterval(ctx.interval);

    ScopedVideoQueue vq;
    ScopedHandle wait_timer(static_cast<HANDLE>(sleepto_create_timer()));
    nv12_scale_t scaler{};
    bool scaler_ready = false;
    uint32_t src_cx = 0;
    uint32_t src_cy = 0;
    uint32_t stale_reads = 0;
    uint64_t last_open_attempt = 0;
    uint64_t next_time = gettime_100ns();
    REFERENCE_TIME sample_ts = 0;

    while (WaitForSingleObject(ctx.stop_event, 0) == WAIT_TIMEOUT) {
        if (!vq) {
            const uint64_t now = gettime_100ns();
            if (last_open_attempt == 0 || now >= last_open_attempt + kReopenThrottle100ns) {
                last_open_attempt = now;
                vq.Reset(video_queue_open());
                stale_reads = 0;
                scaler_ready = false;
                src_cx = 0;
                src_cy = 0;
            }
        }

        ComPtr<IMediaSample> sample;
        if (FAILED(ctx.allocator->GetBuffer(sample.Put(), nullptr, nullptr, 0)) || !sample) {
            if (WaitForSingleObject(ctx.stop_event, 5) != WAIT_TIMEOUT) {
                break;
            }
            continue;
        }

        BYTE *buf = nullptr;
        if (FAILED(sample->GetPointer(&buf)) || !buf || sample->GetSize() < req_size) {
            sample.Reset();
            if (WaitForSingleObject(ctx.stop_event, 5) != WAIT_TIMEOUT) {
                break;
            }
            continue;
        }

        bool got_frame = false;
        if (vq) {
            const enum queue_state st = video_queue_state(vq.Get());
            if (st == SHARED_QUEUE_STATE_STOPPING || st == SHARED_QUEUE_STATE_INVALID) {
                vq.Reset();
                stale_reads = 0;
                scaler_ready = false;
            } else if (st == SHARED_QUEUE_STATE_STARTING) {
                if (++stale_reads >= kMaxStaleReadsBeforeReopen) {
                    vq.Reset();
                    stale_reads = 0;
                    scaler_ready = false;
                }
            } else if (st == SHARED_QUEUE_STATE_READY) {
                uint32_t cur_cx = 0;
                uint32_t cur_cy = 0;
                uint64_t q_iv = 0;
                video_queue_get_info(vq.Get(), &cur_cx, &cur_cy, &q_iv);
                if (VideoDimsValid(cur_cx, cur_cy)) {
                    if (!scaler_ready || cur_cx != src_cx || cur_cy != src_cy) {
                        src_cx = cur_cx;
                        src_cy = cur_cy;
                        nv12_scale_init(&scaler, ctx.dst_fmt, static_cast<int>(ctx.dst_cx),
                                        static_cast<int>(ctx.dst_cy), static_cast<int>(src_cx),
                                        static_cast<int>(src_cy));
                        scaler_ready = true;
                    }
                    uint64_t ts = 0;
                    if (video_queue_read(vq.Get(), &scaler, buf, &ts)) {
                        got_frame = true;
                        stale_reads = 0;
                    } else if (++stale_reads >= kMaxStaleReadsBeforeReopen) {
                        // Release orphaned SHM section handle if writer terminated abruptly.
                        vq.Reset();
                        stale_reads = 0;
                        scaler_ready = false;
                    }
                } else {
                    vq.Reset();
                    stale_reads = 0;
                    scaler_ready = false;
                }
            }
        }

        if (!got_frame) {
            FillStandbyFrame(ctx.dst_fmt, buf, ctx.dst_cx, ctx.dst_cy);
        }

        sample->SetActualDataLength(req_size);
        REFERENCE_TIME end_ts = sample_ts + static_cast<REFERENCE_TIME>(interval);
        sample->SetTime(&sample_ts, &end_ts);
        sample->SetSyncPoint(TRUE);
        sample_ts = end_ts;

        // Guard filter lifetime across downstream synchronous Receive() without leaking on teardown.
        if (!ctx.filter || !ctx.filter->TryAddRef()) {
            break;
        }
        HRESULT hr = ctx.mem_input->Receive(sample.Get());
        sample.Reset();
        const bool filter_destroyed = (ctx.filter->Release() == 0);
        if (filter_destroyed || FAILED(hr)) {
            break;
        }

        next_time += interval;
        if (!sleepto_100ns_interruptible(next_time, ctx.stop_event, wait_timer.Get())) {
            if (WaitForSingleObject(ctx.stop_event, 0) != WAIT_TIMEOUT) {
                break;
            }
            next_time = gettime_100ns();
        }
    }
}

class AwaCastClassFactory final : public IClassFactory {
public:
    AwaCastClassFactory() : ref_(1) { g_dllLocks.fetch_add(1, std::memory_order_relaxed); }
    ~AwaCastClassFactory() { g_dllLocks.fetch_sub(1, std::memory_order_acq_rel); }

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
        ComPtr<AwaCastFilter> filter;
        HRESULT hr = AwaCastFilter::CreateInstance(&filter);
        if (FAILED(hr)) return hr;
        return filter->QueryInterface(riid, ppv);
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
    if (!IsEqualCLSID(rclsid, CLSID_AwaCastVirtualCam)) return CLASS_E_CLASSNOTAVAILABLE;
    auto *raw = new (std::nothrow) AwaCastClassFactory();
    if (!raw) return E_OUTOFMEMORY;
    ComPtr<AwaCastClassFactory> factory = ComPtr<AwaCastClassFactory>::Attach(raw);
    return factory->QueryInterface(riid, ppv);
}

static HRESULT SetRegString(HKEY root, const wchar_t *subkey, const wchar_t *name,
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
    HRESULT hr = SetRegString(HKEY_CLASSES_ROOT, clsid_key.c_str(), nullptr, kFriendlyName);
    if (FAILED(hr)) return hr;
    hr = SetRegString(HKEY_CLASSES_ROOT, inproc_key.c_str(), nullptr, dll_path.c_str());
    if (FAILED(hr)) return hr;
    hr = SetRegString(HKEY_CLASSES_ROOT, inproc_key.c_str(), L"ThreadingModel", L"Both");
    if (FAILED(hr)) return hr;

    ScopedComInit com(COINIT_MULTITHREADED);
    if (!com.IsUsable()) return com.hr();

    ComPtr<IFilterMapper2> fm;
    hr = CoCreateInstance(CLSID_FilterMapper2, nullptr, CLSCTX_INPROC_SERVER, IID_IFilterMapper2,
                          fm.PutVoid());
    if (SUCCEEDED(hr) && fm) {
        REGPINTYPES pin_types[3] = {
            {&MEDIATYPE_Video, &MEDIASUBTYPE_NV12},
            {&MEDIATYPE_Video, &kSubtypeI420},
            {&MEDIATYPE_Video, &MEDIASUBTYPE_YUY2},
        };
        REGFILTERPINS2 pin = {};
        pin.dwFlags = REG_PINFLAG_B_OUTPUT;
        pin.cInstances = 1;
        pin.nMediaTypes = 3;
        pin.lpMediaType = pin_types;
        pin.clsPinCategory = &PIN_CATEGORY_CAPTURE;

        REGFILTER2 rf2 = {};
        rf2.dwVersion = 2;
        rf2.dwMerit = MERIT_DO_NOT_USE;
        rf2.cPins2 = 1;
        rf2.rgPins2 = &pin;

        ComPtr<IMoniker> moniker;
        hr = fm->RegisterFilter(CLSID_AwaCastVirtualCam, kFriendlyName, moniker.Put(),
                                &CLSID_VideoInputDeviceCategory, nullptr, &rf2);
    }
    return hr;
}

STDAPI DllUnregisterServer(void) {
    {
        ScopedComInit com(COINIT_MULTITHREADED);
        if (com.IsUsable()) {
            ComPtr<IFilterMapper2> fm;
            if (SUCCEEDED(CoCreateInstance(CLSID_FilterMapper2, nullptr, CLSCTX_INPROC_SERVER,
                                           IID_IFilterMapper2, fm.PutVoid())) &&
                fm) {
                fm->UnregisterFilter(&CLSID_VideoInputDeviceCategory, nullptr,
                                     CLSID_AwaCastVirtualCam);
            }
        }
    }

    std::wstring clsid_key = std::wstring(L"CLSID\\") + kClsidStr;
    RegDeleteTreeW(HKEY_CLASSES_ROOT, clsid_key.c_str());
    return S_OK;
}
