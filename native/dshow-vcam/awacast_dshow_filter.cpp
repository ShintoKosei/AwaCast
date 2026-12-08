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
#include <cstdint>
#include <cstring>
#include <mutex>
#include <string>
#include <vector>

#include "shared-memory-queue.h"
#include "sleepto.h"
#include "tiny-nv12-scale.h"

// Freshly generated AwaCast DirectShow Filter CLSID (never reused from any third-party project)
// {7E4A91C2-5B83-4D6F-A219-8C3E61F04B2D}
static const GUID CLSID_AwaCastVirtualCam = {
    0x7e4a91c2, 0x5b83, 0x4d6f, {0xa2, 0x19, 0x8c, 0x3e, 0x61, 0xf0, 0x4b, 0x2d}};
static constexpr wchar_t kClsidStr[] = L"{7E4A91C2-5B83-4D6F-A219-8C3E61F04B2D}";
static constexpr wchar_t kFriendlyName[] = L"AwaCast Virtual Camera";

// MEDIASUBTYPE_I420: {30323449-0000-0010-8000-00AA00389B71}
static const GUID kSubtypeI420 = {
    0x30323449, 0x0000, 0x0010, {0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71}};

static HINSTANCE g_hInstance = nullptr;
static std::atomic<long> g_dllLocks{0};

static void FreeMediaTypeFields(AM_MEDIA_TYPE &mt) {
    if (mt.cbFormat != 0 && mt.pbFormat != nullptr) {
        CoTaskMemFree(mt.pbFormat);
        mt.cbFormat = 0;
        mt.pbFormat = nullptr;
    }
    if (mt.pUnk != nullptr) {
        mt.pUnk->Release();
        mt.pUnk = nullptr;
    }
}

static void DeleteMediaTypePtr(AM_MEDIA_TYPE *pmt) {
    if (pmt) {
        FreeMediaTypeFields(*pmt);
        CoTaskMemFree(pmt);
    }
}

static HRESULT CopyMediaTypeTo(AM_MEDIA_TYPE *dst, const AM_MEDIA_TYPE *src) {
    if (!dst || !src) return E_POINTER;
    *dst = *src;
    dst->pUnk = nullptr;
    if (src->cbFormat > 0 && src->pbFormat != nullptr) {
        dst->pbFormat = static_cast<BYTE *>(CoTaskMemAlloc(src->cbFormat));
        if (!dst->pbFormat) {
            dst->cbFormat = 0;
            return E_OUTOFMEMORY;
        }
        std::memcpy(dst->pbFormat, src->pbFormat, src->cbFormat);
    } else {
        dst->pbFormat = nullptr;
        dst->cbFormat = 0;
    }
    if (src->pUnk) {
        dst->pUnk = src->pUnk;
        dst->pUnk->AddRef();
    }
    return S_OK;
}

static AM_MEDIA_TYPE *BuildVideoMediaType(const GUID &subtype, uint32_t w, uint32_t h,
                                          uint64_t interval_100ns) {
    auto *pmt = static_cast<AM_MEDIA_TYPE *>(CoTaskMemAlloc(sizeof(AM_MEDIA_TYPE)));
    if (!pmt) return nullptr;
    std::memset(pmt, 0, sizeof(AM_MEDIA_TYPE));

    auto *vih = static_cast<VIDEOINFOHEADER *>(CoTaskMemAlloc(sizeof(VIDEOINFOHEADER)));
    if (!vih) {
        CoTaskMemFree(pmt);
        return nullptr;
    }
    std::memset(vih, 0, sizeof(VIDEOINFOHEADER));

    DWORD fourcc = MAKEFOURCC('N', 'V', '1', '2');
    WORD bpp = 12;
    DWORD sample_size = w * h * 3 / 2;
    if (IsEqualGUID(subtype, kSubtypeI420)) {
        fourcc = MAKEFOURCC('I', '4', '2', '0');
        bpp = 12;
        sample_size = w * h * 3 / 2;
    } else if (IsEqualGUID(subtype, MEDIASUBTYPE_YUY2)) {
        fourcc = MAKEFOURCC('Y', 'U', 'Y', '2');
        bpp = 16;
        sample_size = w * h * 2;
    }

    vih->rcSource = {0, 0, static_cast<LONG>(w), static_cast<LONG>(h)};
    vih->rcTarget = {0, 0, static_cast<LONG>(w), static_cast<LONG>(h)};
    vih->AvgTimePerFrame = static_cast<REFERENCE_TIME>(interval_100ns ? interval_100ns : 333333);
    vih->dwBitRate = static_cast<DWORD>(
        (static_cast<uint64_t>(sample_size) * 8ULL * 10000000ULL) / vih->AvgTimePerFrame);
    vih->bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    vih->bmiHeader.biWidth = static_cast<LONG>(w);
    vih->bmiHeader.biHeight = static_cast<LONG>(h);
    vih->bmiHeader.biPlanes = 1;
    vih->bmiHeader.biBitCount = bpp;
    vih->bmiHeader.biCompression = fourcc;
    vih->bmiHeader.biSizeImage = sample_size;

    pmt->majortype = MEDIATYPE_Video;
    pmt->subtype = subtype;
    pmt->bFixedSizeSamples = TRUE;
    pmt->bTemporalCompression = FALSE;
    pmt->lSampleSize = sample_size;
    pmt->formattype = FORMAT_VideoInfo;
    pmt->cbFormat = sizeof(VIDEOINFOHEADER);
    pmt->pbFormat = reinterpret_cast<BYTE *>(vih);
    return pmt;
}

static void FillStandbyFrame(enum target_format fmt, uint8_t *dst, uint32_t w, uint32_t h) {
    const size_t y_size = static_cast<size_t>(w) * h;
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
    explicit EnumMediaTypesImpl(std::vector<AM_MEDIA_TYPE *> types, size_t idx = 0)
        : ref_(1), types_(std::move(types)), index_(idx) {
        g_dllLocks.fetch_add(1, std::memory_order_relaxed);
    }
    ~EnumMediaTypesImpl() {
        for (auto *mt : types_) DeleteMediaTypePtr(mt);
        g_dllLocks.fetch_sub(1, std::memory_order_relaxed);
    }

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
    STDMETHODIMP_(ULONG) AddRef() override { return static_cast<ULONG>(ref_.fetch_add(1) + 1); }
    STDMETHODIMP_(ULONG) Release() override {
        ULONG r = static_cast<ULONG>(ref_.fetch_sub(1) - 1);
        if (r == 0) delete this;
        return r;
    }
    STDMETHODIMP Next(ULONG cMediaTypes, AM_MEDIA_TYPE **ppMediaTypes, ULONG *pcFetched) override {
        if (!ppMediaTypes) return E_POINTER;
        ULONG fetched = 0;
        while (fetched < cMediaTypes && index_ < types_.size()) {
            auto *copy = static_cast<AM_MEDIA_TYPE *>(CoTaskMemAlloc(sizeof(AM_MEDIA_TYPE)));
            if (!copy) return E_OUTOFMEMORY;
            if (FAILED(CopyMediaTypeTo(copy, types_[index_]))) {
                CoTaskMemFree(copy);
                return E_OUTOFMEMORY;
            }
            ppMediaTypes[fetched++] = copy;
            ++index_;
        }
        if (pcFetched) *pcFetched = fetched;
        return (fetched == cMediaTypes) ? S_OK : S_FALSE;
    }
    STDMETHODIMP Skip(ULONG cMediaTypes) override {
        index_ += cMediaTypes;
        return (index_ <= types_.size()) ? S_OK : S_FALSE;
    }
    STDMETHODIMP Reset() override {
        index_ = 0;
        return S_OK;
    }
    STDMETHODIMP Clone(IEnumMediaTypes **ppEnum) override {
        if (!ppEnum) return E_POINTER;
        std::vector<AM_MEDIA_TYPE *> dup;
        dup.reserve(types_.size());
        for (auto *mt : types_) {
            auto *copy = static_cast<AM_MEDIA_TYPE *>(CoTaskMemAlloc(sizeof(AM_MEDIA_TYPE)));
            if (!copy || FAILED(CopyMediaTypeTo(copy, mt))) {
                if (copy) CoTaskMemFree(copy);
                for (auto *d : dup) DeleteMediaTypePtr(d);
                return E_OUTOFMEMORY;
            }
            dup.push_back(copy);
        }
        *ppEnum = new EnumMediaTypesImpl(std::move(dup), index_);
        return S_OK;
    }

private:
    std::atomic<long> ref_;
    std::vector<AM_MEDIA_TYPE *> types_;
    size_t index_;
};

class EnumPinsImpl final : public IEnumPins {
public:
    EnumPinsImpl(IPin *pin, size_t idx = 0) : ref_(1), pin_(pin), index_(idx) {
        if (pin_) pin_->AddRef();
        g_dllLocks.fetch_add(1, std::memory_order_relaxed);
    }
    ~EnumPinsImpl() {
        if (pin_) pin_->Release();
        g_dllLocks.fetch_sub(1, std::memory_order_relaxed);
    }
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
    STDMETHODIMP_(ULONG) AddRef() override { return static_cast<ULONG>(ref_.fetch_add(1) + 1); }
    STDMETHODIMP_(ULONG) Release() override {
        ULONG r = static_cast<ULONG>(ref_.fetch_sub(1) - 1);
        if (r == 0) delete this;
        return r;
    }
    STDMETHODIMP Next(ULONG cPins, IPin **ppPins, ULONG *pcFetched) override {
        if (!ppPins) return E_POINTER;
        ULONG fetched = 0;
        if (cPins > 0 && index_ == 0 && pin_) {
            pin_->AddRef();
            ppPins[0] = pin_;
            fetched = 1;
            index_ = 1;
        }
        if (pcFetched) *pcFetched = fetched;
        return (fetched == cPins) ? S_OK : S_FALSE;
    }
    STDMETHODIMP Skip(ULONG cPins) override {
        index_ += cPins;
        return (index_ <= 1) ? S_OK : S_FALSE;
    }
    STDMETHODIMP Reset() override {
        index_ = 0;
        return S_OK;
    }
    STDMETHODIMP Clone(IEnumPins **ppEnum) override {
        if (!ppEnum) return E_POINTER;
        *ppEnum = new EnumPinsImpl(pin_, index_);
        return S_OK;
    }

private:
    std::atomic<long> ref_;
    IPin *pin_;
    size_t index_;
};

class AwaCastOutputPin final : public IPin, public IAMStreamConfig, public IKsPropertySet {
public:
    explicit AwaCastOutputPin(AwaCastFilter *filter);
    ~AwaCastOutputPin();

    void StartStreaming();
    void StopStreaming();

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
    static DWORD WINAPI ThreadProc(LPVOID param);
    void StreamLoop();
    void RefreshPreferredInfo();
    std::vector<AM_MEDIA_TYPE *> BuildSupportedTypes();
    bool ExtractFormat(const AM_MEDIA_TYPE *pmt, enum target_format *fmt, uint32_t *w, uint32_t *h,
                       uint64_t *interval) const;

    AwaCastFilter *filter_;
    std::mutex mu_;
    IPin *connected_ = nullptr;
    IMemInputPin *mem_input_ = nullptr;
    IMemAllocator *allocator_ = nullptr;
    AM_MEDIA_TYPE current_mt_{};
    bool has_mt_ = false;

    uint32_t pref_cx_ = 1280;
    uint32_t pref_cy_ = 720;
    uint64_t pref_interval_ = 333333; // 30 fps default until queue reports

    HANDLE thread_ = nullptr;
    HANDLE stop_event_ = nullptr;
};

class AwaCastFilter final : public IBaseFilter, public IAMFilterMiscFlags {
public:
    AwaCastFilter() : ref_(1), state_(State_Stopped) {
        g_dllLocks.fetch_add(1, std::memory_order_relaxed);
        pin_ = new AwaCastOutputPin(this);
    }
    ~AwaCastFilter() {
        Stop();
        delete pin_;
        if (clock_) clock_->Release();
        g_dllLocks.fetch_sub(1, std::memory_order_relaxed);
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
    STDMETHODIMP_(ULONG) AddRef() override { return static_cast<ULONG>(ref_.fetch_add(1) + 1); }
    STDMETHODIMP_(ULONG) Release() override {
        ULONG r = static_cast<ULONG>(ref_.fetch_sub(1) - 1);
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
        std::lock_guard<std::mutex> lk(mu_);
        if (state_ != State_Stopped) {
            state_ = State_Stopped;
            pin_->StopStreaming();
        }
        return S_OK;
    }
    STDMETHODIMP Pause() override {
        std::lock_guard<std::mutex> lk(mu_);
        if (state_ == State_Stopped) {
            pin_->StartStreaming();
        }
        state_ = State_Paused;
        return S_OK;
    }
    STDMETHODIMP Run(REFERENCE_TIME) override {
        std::lock_guard<std::mutex> lk(mu_);
        if (state_ == State_Stopped) {
            pin_->StartStreaming();
        }
        state_ = State_Running;
        return S_OK;
    }
    STDMETHODIMP GetState(DWORD, FILTER_STATE *State) override {
        if (!State) return E_POINTER;
        std::lock_guard<std::mutex> lk(mu_);
        *State = state_;
        return (state_ == State_Paused) ? VFW_S_CANT_CUE : S_OK;
    }
    STDMETHODIMP SetSyncSource(IReferenceClock *pClock) override {
        std::lock_guard<std::mutex> lk(mu_);
        if (clock_) clock_->Release();
        clock_ = pClock;
        if (clock_) clock_->AddRef();
        return S_OK;
    }
    STDMETHODIMP GetSyncSource(IReferenceClock **pClock) override {
        if (!pClock) return E_POINTER;
        std::lock_guard<std::mutex> lk(mu_);
        *pClock = clock_;
        if (clock_) clock_->AddRef();
        return S_OK;
    }

    // IBaseFilter
    STDMETHODIMP EnumPins(IEnumPins **ppEnum) override {
        if (!ppEnum) return E_POINTER;
        *ppEnum = new EnumPinsImpl(pin_);
        return S_OK;
    }
    STDMETHODIMP FindPin(LPCWSTR Id, IPin **ppPin) override {
        if (!ppPin) return E_POINTER;
        if (Id && wcscmp(Id, L"Output") == 0) {
            pin_->AddRef();
            *ppPin = pin_;
            return S_OK;
        }
        *ppPin = nullptr;
        return VFW_E_NOT_FOUND;
    }
    STDMETHODIMP QueryFilterInfo(FILTER_INFO *pInfo) override {
        if (!pInfo) return E_POINTER;
        std::lock_guard<std::mutex> lk(mu_);
        StringCchCopyW(pInfo->achName, MAX_FILTER_NAME, name_.c_str());
        pInfo->pGraph = graph_;
        if (graph_) graph_->AddRef();
        return S_OK;
    }
    STDMETHODIMP JoinFilterGraph(IFilterGraph *pGraph, LPCWSTR pName) override {
        std::lock_guard<std::mutex> lk(mu_);
        graph_ = pGraph;
        name_ = pName ? pName : kFriendlyName;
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
    std::atomic<long> ref_;
    std::mutex mu_;
    FILTER_STATE state_;
    IReferenceClock *clock_ = nullptr;
    IFilterGraph *graph_ = nullptr;
    std::wstring name_ = kFriendlyName;
    AwaCastOutputPin *pin_ = nullptr;
};

AwaCastOutputPin::AwaCastOutputPin(AwaCastFilter *filter) : filter_(filter) {
    stop_event_ = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    RefreshPreferredInfo();
    auto *def = BuildVideoMediaType(MEDIASUBTYPE_NV12, pref_cx_, pref_cy_, pref_interval_);
    if (def) {
        CopyMediaTypeTo(&current_mt_, def);
        DeleteMediaTypePtr(def);
        has_mt_ = true;
    }
}

AwaCastOutputPin::~AwaCastOutputPin() {
    StopStreaming();
    Disconnect();
    if (has_mt_) FreeMediaTypeFields(current_mt_);
    if (stop_event_) CloseHandle(stop_event_);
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

void AwaCastOutputPin::RefreshPreferredInfo() {
    video_queue_t *vq = video_queue_open();
    if (vq) {
        uint32_t cx = 0, cy = 0;
        uint64_t iv = 0;
        video_queue_get_info(vq, &cx, &cy, &iv);
        if (cx >= 16 && cy >= 16) {
            pref_cx_ = cx;
            pref_cy_ = cy;
            if (iv > 0) pref_interval_ = iv;
        }
        video_queue_close(vq);
    }
}

bool AwaCastOutputPin::ExtractFormat(const AM_MEDIA_TYPE *pmt, enum target_format *fmt,
                                     uint32_t *w, uint32_t *h, uint64_t *interval) const {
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
    uint64_t iv = pref_interval_;
    if (IsEqualGUID(pmt->formattype, FORMAT_VideoInfo) && pmt->cbFormat >= sizeof(VIDEOINFOHEADER)) {
        auto *vih = reinterpret_cast<const VIDEOINFOHEADER *>(pmt->pbFormat);
        bih = &vih->bmiHeader;
        if (vih->AvgTimePerFrame > 0) iv = static_cast<uint64_t>(vih->AvgTimePerFrame);
    } else if (IsEqualGUID(pmt->formattype, FORMAT_VideoInfo2) &&
               pmt->cbFormat >= sizeof(VIDEOINFOHEADER2)) {
        auto *vih2 = reinterpret_cast<const VIDEOINFOHEADER2 *>(pmt->pbFormat);
        bih = &vih2->bmiHeader;
        if (vih2->AvgTimePerFrame > 0) iv = static_cast<uint64_t>(vih2->AvgTimePerFrame);
    } else {
        return false;
    }
    LONG bw = bih->biWidth;
    LONG bh = bih->biHeight < 0 ? -bih->biHeight : bih->biHeight;
    if (bw < 16 || bh < 16 || (bw % 2) != 0 || (bh % 2) != 0) return false;
    if (fmt) *fmt = f;
    if (w) *w = static_cast<uint32_t>(bw);
    if (h) *h = static_cast<uint32_t>(bh);
    if (interval) *interval = iv;
    return true;
}

std::vector<AM_MEDIA_TYPE *> AwaCastOutputPin::BuildSupportedTypes() {
    RefreshPreferredInfo();
    std::vector<AM_MEDIA_TYPE *> list;
    const GUID subtypes[3] = {MEDIASUBTYPE_NV12, kSubtypeI420, MEDIASUBTYPE_YUY2};
    for (const auto &st : subtypes) {
        if (auto *mt = BuildVideoMediaType(st, pref_cx_, pref_cy_, pref_interval_)) {
            list.push_back(mt);
        }
    }
    return list;
}

STDMETHODIMP AwaCastOutputPin::QueryAccept(const AM_MEDIA_TYPE *pmt) {
    return ExtractFormat(pmt, nullptr, nullptr, nullptr, nullptr) ? S_OK : S_FALSE;
}

STDMETHODIMP AwaCastOutputPin::EnumMediaTypes(IEnumMediaTypes **ppEnum) {
    if (!ppEnum) return E_POINTER;
    *ppEnum = new EnumMediaTypesImpl(BuildSupportedTypes());
    return S_OK;
}

STDMETHODIMP AwaCastOutputPin::Connect(IPin *pReceivePin, const AM_MEDIA_TYPE *pmt) {
    if (!pReceivePin) return E_POINTER;
    std::lock_guard<std::mutex> lk(mu_);
    if (connected_) return VFW_E_ALREADY_CONNECTED;

    std::vector<AM_MEDIA_TYPE *> candidates;
    if (pmt && ExtractFormat(pmt, nullptr, nullptr, nullptr, nullptr)) {
        auto *copy = static_cast<AM_MEDIA_TYPE *>(CoTaskMemAlloc(sizeof(AM_MEDIA_TYPE)));
        if (copy && SUCCEEDED(CopyMediaTypeTo(copy, pmt))) candidates.push_back(copy);
    }
    for (auto *m : BuildSupportedTypes()) candidates.push_back(m);

    HRESULT hr = VFW_E_NO_ACCEPTABLE_TYPES;
    for (auto *cand : candidates) {
        if (SUCCEEDED(pReceivePin->ReceiveConnection(this, cand))) {
            IMemInputPin *mip = nullptr;
            if (SUCCEEDED(pReceivePin->QueryInterface(IID_IMemInputPin,
                                                      reinterpret_cast<void **>(&mip)))) {
                IMemAllocator *alloc = nullptr;
                if (FAILED(mip->GetAllocator(&alloc)) || !alloc) {
                    CoCreateInstance(CLSID_MemoryAllocator, nullptr, CLSCTX_INPROC_SERVER,
                                     IID_IMemAllocator, reinterpret_cast<void **>(&alloc));
                }
                if (alloc) {
                    ALLOCATOR_PROPERTIES req{}, actual{};
                    req.cBuffers = 2;
                    req.cbBuffer = static_cast<long>(cand->lSampleSize);
                    req.cbAlign = 1;
                    alloc->SetProperties(&req, &actual);
                    mip->NotifyAllocator(alloc, FALSE);

                    if (has_mt_) FreeMediaTypeFields(current_mt_);
                    CopyMediaTypeTo(&current_mt_, cand);
                    has_mt_ = true;
                    connected_ = pReceivePin;
                    connected_->AddRef();
                    mem_input_ = mip;
                    allocator_ = alloc;
                    hr = S_OK;
                    break;
                }
                mip->Release();
            }
            pReceivePin->Disconnect();
        }
    }
    for (auto *c : candidates) DeleteMediaTypePtr(c);
    return hr;
}

STDMETHODIMP AwaCastOutputPin::Disconnect() {
    std::lock_guard<std::mutex> lk(mu_);
    if (allocator_) {
        allocator_->Decommit();
        allocator_->Release();
        allocator_ = nullptr;
    }
    if (mem_input_) {
        mem_input_->Release();
        mem_input_ = nullptr;
    }
    if (connected_) {
        connected_->Release();
        connected_ = nullptr;
    }
    return S_OK;
}

STDMETHODIMP AwaCastOutputPin::ConnectedTo(IPin **pPin) {
    if (!pPin) return E_POINTER;
    std::lock_guard<std::mutex> lk(mu_);
    if (!connected_) {
        *pPin = nullptr;
        return VFW_E_NOT_CONNECTED;
    }
    connected_->AddRef();
    *pPin = connected_;
    return S_OK;
}

STDMETHODIMP AwaCastOutputPin::ConnectionMediaType(AM_MEDIA_TYPE *pmt) {
    if (!pmt) return E_POINTER;
    std::lock_guard<std::mutex> lk(mu_);
    if (!connected_ || !has_mt_) return VFW_E_NOT_CONNECTED;
    return CopyMediaTypeTo(pmt, &current_mt_);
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
    if (!pmt) return E_POINTER;
    if (!ExtractFormat(pmt, nullptr, nullptr, nullptr, nullptr)) return VFW_E_TYPE_NOT_ACCEPTED;
    std::lock_guard<std::mutex> lk(mu_);
    if (has_mt_) FreeMediaTypeFields(current_mt_);
    has_mt_ = SUCCEEDED(CopyMediaTypeTo(&current_mt_, pmt));
    return has_mt_ ? S_OK : E_OUTOFMEMORY;
}

STDMETHODIMP AwaCastOutputPin::GetFormat(AM_MEDIA_TYPE **ppmt) {
    if (!ppmt) return E_POINTER;
    std::lock_guard<std::mutex> lk(mu_);
    RefreshPreferredInfo();
    if (!has_mt_) {
        *ppmt = BuildVideoMediaType(MEDIASUBTYPE_NV12, pref_cx_, pref_cy_, pref_interval_);
        return *ppmt ? S_OK : E_OUTOFMEMORY;
    }
    auto *copy = static_cast<AM_MEDIA_TYPE *>(CoTaskMemAlloc(sizeof(AM_MEDIA_TYPE)));
    if (!copy) return E_OUTOFMEMORY;
    HRESULT hr = CopyMediaTypeTo(copy, &current_mt_);
    if (FAILED(hr)) {
        CoTaskMemFree(copy);
        return hr;
    }
    *ppmt = copy;
    return S_OK;
}

STDMETHODIMP AwaCastOutputPin::GetNumberOfCapabilities(int *piCount, int *piSize) {
    if (!piCount || !piSize) return E_POINTER;
    *piCount = 3;
    *piSize = sizeof(VIDEO_STREAM_CONFIG_CAPS);
    return S_OK;
}

STDMETHODIMP AwaCastOutputPin::GetStreamCaps(int iIndex, AM_MEDIA_TYPE **ppmt, BYTE *pSCC) {
    if (!ppmt || !pSCC) return E_POINTER;
    if (iIndex < 0 || iIndex >= 3) return S_FALSE;
    RefreshPreferredInfo();
    const GUID subtypes[3] = {MEDIASUBTYPE_NV12, kSubtypeI420, MEDIASUBTYPE_YUY2};
    *ppmt = BuildVideoMediaType(subtypes[iIndex], pref_cx_, pref_cy_, pref_interval_);
    if (!*ppmt) return E_OUTOFMEMORY;

    auto *caps = reinterpret_cast<VIDEO_STREAM_CONFIG_CAPS *>(pSCC);
    std::memset(caps, 0, sizeof(VIDEO_STREAM_CONFIG_CAPS));
    caps->guid = FORMAT_VideoInfo;
    caps->InputSize = {static_cast<LONG>(pref_cx_), static_cast<LONG>(pref_cy_)};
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

void AwaCastOutputPin::StartStreaming() {
    if (thread_ || !connected_ || !mem_input_ || !allocator_) return;
    ResetEvent(stop_event_);
    allocator_->Commit();
    thread_ = CreateThread(nullptr, 0, &AwaCastOutputPin::ThreadProc, this, 0, nullptr);
}

void AwaCastOutputPin::StopStreaming() {
    if (thread_) {
        SetEvent(stop_event_);
        if (allocator_) allocator_->Decommit();
        WaitForSingleObject(thread_, 3000);
        CloseHandle(thread_);
        thread_ = nullptr;
    }
}

DWORD WINAPI AwaCastOutputPin::ThreadProc(LPVOID param) {
    static_cast<AwaCastOutputPin *>(param)->StreamLoop();
    return 0;
}

void AwaCastOutputPin::StreamLoop() {
    enum target_format dst_fmt = TARGET_FORMAT_NV12;
    uint32_t dst_cx = 1280, dst_cy = 720;
    uint64_t interval = 333333;
    {
        std::lock_guard<std::mutex> lk(mu_);
        ExtractFormat(&current_mt_, &dst_fmt, &dst_cx, &dst_cy, &interval);
    }

    video_queue_t *vq = nullptr;
    nv12_scale_t scaler{};
    uint32_t src_cx = 0, src_cy = 0;
    uint64_t next_time = gettime_100ns();
    REFERENCE_TIME sample_ts = 0;

    while (WaitForSingleObject(stop_event_, 0) == WAIT_TIMEOUT) {
        if (!vq) {
            vq = video_queue_open();
            if (vq && video_queue_state(vq) == SHARED_QUEUE_STATE_READY) {
                uint64_t q_iv = 0;
                video_queue_get_info(vq, &src_cx, &src_cy, &q_iv);
                if (src_cx >= 16 && src_cy >= 16) {
                    nv12_scale_init(&scaler, dst_fmt, static_cast<int>(dst_cx),
                                    static_cast<int>(dst_cy), static_cast<int>(src_cx),
                                    static_cast<int>(src_cy));
                }
            }
        }

        IMediaSample *sample = nullptr;
        if (FAILED(allocator_->GetBuffer(&sample, nullptr, nullptr, 0)) || !sample) {
            Sleep(5);
            continue;
        }

        BYTE *buf = nullptr;
        sample->GetPointer(&buf);
        const long req_size = static_cast<long>(
            dst_fmt == TARGET_FORMAT_YUY2 ? (dst_cx * dst_cy * 2) : (dst_cx * dst_cy * 3 / 2));

        bool got_frame = false;
        if (vq) {
            enum queue_state st = video_queue_state(vq);
            if (st == SHARED_QUEUE_STATE_STOPPING || st == SHARED_QUEUE_STATE_INVALID) {
                video_queue_close(vq);
                vq = nullptr;
            } else if (st == SHARED_QUEUE_STATE_READY) {
                uint32_t cur_cx = 0, cur_cy = 0;
                uint64_t q_iv = 0;
                video_queue_get_info(vq, &cur_cx, &cur_cy, &q_iv);
                if (cur_cx != src_cx || cur_cy != src_cy) {
                    src_cx = cur_cx;
                    src_cy = cur_cy;
                    nv12_scale_init(&scaler, dst_fmt, static_cast<int>(dst_cx),
                                    static_cast<int>(dst_cy), static_cast<int>(src_cx),
                                    static_cast<int>(src_cy));
                }
                uint64_t ts = 0;
                if (buf && sample->GetSize() >= req_size &&
                    video_queue_read(vq, &scaler, buf, &ts)) {
                    got_frame = true;
                }
            }
        }

        if (!got_frame && buf && sample->GetSize() >= req_size) {
            FillStandbyFrame(dst_fmt, buf, dst_cx, dst_cy);
        }

        sample->SetActualDataLength(req_size);
        REFERENCE_TIME end_ts = sample_ts + static_cast<REFERENCE_TIME>(interval);
        sample->SetTime(&sample_ts, &end_ts);
        sample->SetSyncPoint(TRUE);
        sample_ts = end_ts;

        HRESULT hr = mem_input_->Receive(sample);
        sample->Release();
        if (FAILED(hr)) break;

        next_time += interval;
        if (!sleepto_100ns(next_time)) {
            next_time = gettime_100ns();
        }
    }

    if (vq) video_queue_close(vq);
}

class AwaCastClassFactory final : public IClassFactory {
public:
    AwaCastClassFactory() : ref_(1) { g_dllLocks.fetch_add(1, std::memory_order_relaxed); }
    ~AwaCastClassFactory() { g_dllLocks.fetch_sub(1, std::memory_order_relaxed); }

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
        auto *filter = new AwaCastFilter();
        HRESULT hr = filter->QueryInterface(riid, ppv);
        filter->Release();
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

BOOL APIENTRY DllMain(HINSTANCE hInst, DWORD reason, LPVOID) {
    if (reason == DLL_PROCESS_ATTACH) {
        g_hInstance = hInst;
        DisableThreadLibraryCalls(hInst);
    }
    return TRUE;
}

STDAPI DllCanUnloadNow(void) { return (g_dllLocks.load() == 0) ? S_OK : S_FALSE; }

STDAPI DllGetClassObject(REFCLSID rclsid, REFIID riid, LPVOID *ppv) {
    if (!IsEqualCLSID(rclsid, CLSID_AwaCastVirtualCam)) return CLASS_E_CLASSNOTAVAILABLE;
    auto *factory = new AwaCastClassFactory();
    HRESULT hr = factory->QueryInterface(riid, ppv);
    factory->Release();
    return hr;
}

static HRESULT SetRegString(HKEY root, const wchar_t *subkey, const wchar_t *name,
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
    HRESULT hr = SetRegString(HKEY_CLASSES_ROOT, clsid_key.c_str(), nullptr, kFriendlyName);
    if (FAILED(hr)) return hr;
    hr = SetRegString(HKEY_CLASSES_ROOT, inproc_key.c_str(), nullptr, dll_path);
    if (FAILED(hr)) return hr;
    hr = SetRegString(HKEY_CLASSES_ROOT, inproc_key.c_str(), L"ThreadingModel", L"Both");
    if (FAILED(hr)) return hr;

    CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    IFilterMapper2 *fm = nullptr;
    hr = CoCreateInstance(CLSID_FilterMapper2, nullptr, CLSCTX_INPROC_SERVER, IID_IFilterMapper2,
                          reinterpret_cast<void **>(&fm));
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

        IMoniker *moniker = nullptr;
        hr = fm->RegisterFilter(CLSID_AwaCastVirtualCam, kFriendlyName, &moniker,
                                &CLSID_VideoInputDeviceCategory, nullptr, &rf2);
        if (moniker) moniker->Release();
        fm->Release();
    }
    CoUninitialize();
    return hr;
}

STDAPI DllUnregisterServer(void) {
    CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    IFilterMapper2 *fm = nullptr;
    if (SUCCEEDED(CoCreateInstance(CLSID_FilterMapper2, nullptr, CLSCTX_INPROC_SERVER,
                                   IID_IFilterMapper2, reinterpret_cast<void **>(&fm))) &&
        fm) {
        fm->UnregisterFilter(&CLSID_VideoInputDeviceCategory, nullptr, CLSID_AwaCastVirtualCam);
        fm->Release();
    }
    CoUninitialize();

    std::wstring clsid_key = std::wstring(L"CLSID\\") + kClsidStr;
    RegDeleteTreeW(HKEY_CLASSES_ROOT, clsid_key.c_str());
    return S_OK;
}
