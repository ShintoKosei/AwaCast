/*
 * AwaCast Virtual Camera Zero-Dependency C++17 RAII Wrappers
 * Copyright (C) 2026 ShintoKosei
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

#pragma once

#include <windows.h>
#include <unknwn.h>

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <string>
#include <utility>
#include <vector>

#include "shared-memory-queue.h"

namespace awacast {

template <typename T>
class ComPtr {
public:
    ComPtr() noexcept = default;
    ComPtr(std::nullptr_t) noexcept {}

    ComPtr(const ComPtr &other) noexcept : ptr_(other.ptr_) {
        if (ptr_) ptr_->AddRef();
    }

    ComPtr(ComPtr &&other) noexcept : ptr_(other.ptr_) { other.ptr_ = nullptr; }

    ~ComPtr() noexcept { Reset(); }

    ComPtr &operator=(std::nullptr_t) noexcept {
        Reset();
        return *this;
    }

    ComPtr &operator=(const ComPtr &other) noexcept {
        if (this != &other) {
            T *next = other.ptr_;
            if (next) next->AddRef();
            T *prev = ptr_;
            ptr_ = next;
            if (prev) prev->Release();
        }
        return *this;
    }

    ComPtr &operator=(ComPtr &&other) noexcept {
        if (this != &other) {
            T *prev = ptr_;
            ptr_ = other.ptr_;
            other.ptr_ = nullptr;
            if (prev) prev->Release();
        }
        return *this;
    }

    static ComPtr Attach(T *ptr) noexcept {
        ComPtr out;
        out.ptr_ = ptr;
        return out;
    }

    static ComPtr CopyFrom(T *ptr) noexcept {
        ComPtr out;
        if (ptr) {
            ptr->AddRef();
            out.ptr_ = ptr;
        }
        return out;
    }

    void Reset() noexcept {
        T *prev = ptr_;
        ptr_ = nullptr;
        if (prev) prev->Release();
    }

    T *Detach() noexcept {
        T *out = ptr_;
        ptr_ = nullptr;
        return out;
    }

    T **Put() noexcept {
        Reset();
        return &ptr_;
    }

    void **PutVoid() noexcept {
        Reset();
        return reinterpret_cast<void **>(&ptr_);
    }

    HRESULT CopyTo(T **out) const noexcept {
        if (!out) return E_POINTER;
        *out = ptr_;
        if (ptr_) ptr_->AddRef();
        return S_OK;
    }

    template <typename U>
    HRESULT As(ComPtr<U> *out) const noexcept {
        if (!out) return E_POINTER;
        out->Reset();
        if (!ptr_) return E_NOINTERFACE;
        return ptr_->QueryInterface(__uuidof(U), out->PutVoid());
    }

    void Swap(ComPtr &other) noexcept { std::swap(ptr_, other.ptr_); }

    T *Get() const noexcept { return ptr_; }
    T *operator->() const noexcept { return ptr_; }
    explicit operator bool() const noexcept { return ptr_ != nullptr; }

private:
    T *ptr_ = nullptr;
};

class ScopedHandle {
public:
    ScopedHandle() noexcept = default;
    explicit ScopedHandle(HANDLE h) noexcept : h_(Normalize(h)) {}

    ScopedHandle(const ScopedHandle &) = delete;
    ScopedHandle &operator=(const ScopedHandle &) = delete;

    ScopedHandle(ScopedHandle &&other) noexcept : h_(other.Detach()) {}
    ScopedHandle &operator=(ScopedHandle &&other) noexcept {
        if (this != &other) {
            Reset(other.Detach());
        }
        return *this;
    }

    ~ScopedHandle() noexcept { Reset(); }

    void Reset(HANDLE next = nullptr) noexcept {
        HANDLE prev = h_;
        h_ = Normalize(next);
        if (prev != nullptr) {
            CloseHandle(prev);
        }
    }

    HANDLE Detach() noexcept {
        HANDLE out = h_;
        h_ = nullptr;
        return out;
    }

    HANDLE Get() const noexcept { return h_; }
    bool IsValid() const noexcept { return h_ != nullptr; }
    explicit operator bool() const noexcept { return IsValid(); }

private:
    static HANDLE Normalize(HANDLE h) noexcept {
        return (h == INVALID_HANDLE_VALUE) ? nullptr : h;
    }

    HANDLE h_ = nullptr;
};

class CritSec {
public:
    CritSec() noexcept {
        if (!InitializeCriticalSectionEx(&cs_, 4000, CRITICAL_SECTION_NO_DEBUG_INFO)) {
            InitializeCriticalSection(&cs_);
        }
    }

    ~CritSec() noexcept { DeleteCriticalSection(&cs_); }

    CritSec(const CritSec &) = delete;
    CritSec &operator=(const CritSec &) = delete;
    CritSec(CritSec &&) = delete;
    CritSec &operator=(CritSec &&) = delete;

    void Lock() noexcept { EnterCriticalSection(&cs_); }
    void Unlock() noexcept { LeaveCriticalSection(&cs_); }
    bool TryLock() noexcept { return TryEnterCriticalSection(&cs_) != FALSE; }

private:
    CRITICAL_SECTION cs_{};
};

class ScopedCritSec {
public:
    explicit ScopedCritSec(CritSec &cs) noexcept : cs_(&cs), locked_(true) { cs_->Lock(); }

    ScopedCritSec(const ScopedCritSec &) = delete;
    ScopedCritSec &operator=(const ScopedCritSec &) = delete;

    ~ScopedCritSec() noexcept { Unlock(); }

    void Unlock() noexcept {
        if (locked_) {
            locked_ = false;
            cs_->Unlock();
        }
    }

    void Lock() noexcept {
        if (!locked_) {
            cs_->Lock();
            locked_ = true;
        }
    }

private:
    CritSec *cs_;
    bool locked_;
};

class ScopedSrwLock {
public:
    explicit ScopedSrwLock(SRWLOCK &lock) noexcept : lock_(&lock), locked_(true) {
        AcquireSRWLockExclusive(lock_);
    }

    ScopedSrwLock(const ScopedSrwLock &) = delete;
    ScopedSrwLock &operator=(const ScopedSrwLock &) = delete;

    ~ScopedSrwLock() noexcept { Unlock(); }

    void Unlock() noexcept {
        if (locked_) {
            locked_ = false;
            ReleaseSRWLockExclusive(lock_);
        }
    }

private:
    SRWLOCK *lock_;
    bool locked_;
};

class ScopedRegKey {
public:
    ScopedRegKey() noexcept = default;
    explicit ScopedRegKey(HKEY key) noexcept : key_(key) {}

    ScopedRegKey(const ScopedRegKey &) = delete;
    ScopedRegKey &operator=(const ScopedRegKey &) = delete;

    ~ScopedRegKey() noexcept { Reset(); }

    void Reset(HKEY next = nullptr) noexcept {
        HKEY prev = key_;
        key_ = next;
        if (prev != nullptr) {
            RegCloseKey(prev);
        }
    }

    HKEY *Put() noexcept {
        Reset();
        return &key_;
    }

    HKEY Get() const noexcept { return key_; }
    explicit operator bool() const noexcept { return key_ != nullptr; }

private:
    HKEY key_ = nullptr;
};

class ScopedHModule {
public:
    ScopedHModule() noexcept = default;
    explicit ScopedHModule(HMODULE mod) noexcept : mod_(mod) {}

    ScopedHModule(const ScopedHModule &) = delete;
    ScopedHModule &operator=(const ScopedHModule &) = delete;

    ScopedHModule(ScopedHModule &&other) noexcept : mod_(other.Detach()) {}
    ScopedHModule &operator=(ScopedHModule &&other) noexcept {
        if (this != &other) {
            Reset(other.Detach());
        }
        return *this;
    }

    ~ScopedHModule() noexcept { Reset(); }

    void Reset(HMODULE next = nullptr) noexcept {
        HMODULE prev = mod_;
        mod_ = next;
        if (prev != nullptr) {
            FreeLibrary(prev);
        }
    }

    HMODULE Detach() noexcept {
        HMODULE out = mod_;
        mod_ = nullptr;
        return out;
    }

    HMODULE Get() const noexcept { return mod_; }
    explicit operator bool() const noexcept { return mod_ != nullptr; }

private:
    HMODULE mod_ = nullptr;
};

class ScopedComInit {
public:
    explicit ScopedComInit(DWORD coinit = COINIT_MULTITHREADED) noexcept
        : hr_(CoInitializeEx(nullptr, coinit)), active_(SUCCEEDED(hr_)) {}

    ScopedComInit(const ScopedComInit &) = delete;
    ScopedComInit &operator=(const ScopedComInit &) = delete;

    ~ScopedComInit() noexcept {
        if (active_) {
            CoUninitialize();
        }
    }

    HRESULT hr() const noexcept { return hr_; }
    bool IsUsable() const noexcept { return SUCCEEDED(hr_) || hr_ == RPC_E_CHANGED_MODE; }
    bool WasInitializedByUs() const noexcept { return active_; }

private:
    HRESULT hr_;
    bool active_;
};

class ScopedVideoQueue {
public:
    ScopedVideoQueue() noexcept = default;
    explicit ScopedVideoQueue(video_queue_t *vq) noexcept : vq_(vq) {}

    ScopedVideoQueue(const ScopedVideoQueue &) = delete;
    ScopedVideoQueue &operator=(const ScopedVideoQueue &) = delete;

    ScopedVideoQueue(ScopedVideoQueue &&other) noexcept : vq_(other.Detach()) {}
    ScopedVideoQueue &operator=(ScopedVideoQueue &&other) noexcept {
        if (this != &other) {
            Reset(other.Detach());
        }
        return *this;
    }

    ~ScopedVideoQueue() noexcept { Reset(); }

    void Reset(video_queue_t *next = nullptr) noexcept {
        video_queue_t *prev = vq_;
        vq_ = next;
        if (prev != nullptr) {
            video_queue_close(prev);
        }
    }

    video_queue_t *Detach() noexcept {
        video_queue_t *out = vq_;
        vq_ = nullptr;
        return out;
    }

    video_queue_t *Get() const noexcept { return vq_; }
    explicit operator bool() const noexcept { return vq_ != nullptr; }

private:
    video_queue_t *vq_ = nullptr;
};

inline bool GetCurrentModulePath(HINSTANCE hInst, std::wstring *out) {
    if (!out) return false;
    out->clear();
    std::vector<wchar_t> buf(260, L'\0');
    while (buf.size() <= 32768) {
        SetLastError(ERROR_SUCCESS);
        DWORD len = GetModuleFileNameW(hInst, buf.data(), static_cast<DWORD>(buf.size()));
        if (len == 0) {
            return false;
        }
        if (len < buf.size() - 1 && GetLastError() != ERROR_INSUFFICIENT_BUFFER) {
            out->assign(buf.data(), len);
            return true;
        }
        if (buf.size() >= 32768) {
            return false;
        }
        buf.resize(buf.size() * 2, L'\0');
    }
    return false;
}

#if defined(AWACAST_RAII_ENABLE_DSHOW)

inline void FreeMediaTypeFields(AM_MEDIA_TYPE &mt) noexcept {
    if (mt.cbFormat != 0 && mt.pbFormat != nullptr) {
        CoTaskMemFree(mt.pbFormat);
    }
    mt.cbFormat = 0;
    mt.pbFormat = nullptr;
    if (mt.pUnk != nullptr) {
        IUnknown *unk = mt.pUnk;
        mt.pUnk = nullptr;
        unk->Release();
    }
}

inline void DeleteMediaTypePtr(AM_MEDIA_TYPE *pmt) noexcept {
    if (pmt != nullptr) {
        FreeMediaTypeFields(*pmt);
        CoTaskMemFree(pmt);
    }
}

inline HRESULT CopyMediaTypeTo(AM_MEDIA_TYPE *dst, const AM_MEDIA_TYPE *src) noexcept {
    if (!dst || !src) return E_POINTER;
    AM_MEDIA_TYPE tmp = *src;
    tmp.pbFormat = nullptr;
    tmp.cbFormat = 0;
    tmp.pUnk = nullptr;

    if (src->cbFormat > 0 && src->pbFormat != nullptr) {
        tmp.pbFormat = static_cast<BYTE *>(CoTaskMemAlloc(src->cbFormat));
        if (!tmp.pbFormat) {
            return E_OUTOFMEMORY;
        }
        std::memcpy(tmp.pbFormat, src->pbFormat, src->cbFormat);
        tmp.cbFormat = src->cbFormat;
    }
    if (src->pUnk != nullptr) {
        tmp.pUnk = src->pUnk;
        tmp.pUnk->AddRef();
    }
    *dst = tmp;
    return S_OK;
}

class ScopedMediaTypePtr {
public:
    ScopedMediaTypePtr() noexcept = default;
    explicit ScopedMediaTypePtr(AM_MEDIA_TYPE *pmt) noexcept : pmt_(pmt) {}

    ScopedMediaTypePtr(const ScopedMediaTypePtr &) = delete;
    ScopedMediaTypePtr &operator=(const ScopedMediaTypePtr &) = delete;

    ScopedMediaTypePtr(ScopedMediaTypePtr &&other) noexcept : pmt_(other.Detach()) {}
    ScopedMediaTypePtr &operator=(ScopedMediaTypePtr &&other) noexcept {
        if (this != &other) {
            Reset(other.Detach());
        }
        return *this;
    }

    ~ScopedMediaTypePtr() noexcept { Reset(); }

    void Reset(AM_MEDIA_TYPE *next = nullptr) noexcept {
        AM_MEDIA_TYPE *prev = pmt_;
        pmt_ = next;
        if (prev != nullptr) {
            DeleteMediaTypePtr(prev);
        }
    }

    AM_MEDIA_TYPE *Detach() noexcept {
        AM_MEDIA_TYPE *out = pmt_;
        pmt_ = nullptr;
        return out;
    }

    static HRESULT CloneFrom(const AM_MEDIA_TYPE *src, ScopedMediaTypePtr *out) noexcept {
        if (!src || !out) return E_POINTER;
        out->Reset();
        auto *copy = static_cast<AM_MEDIA_TYPE *>(CoTaskMemAlloc(sizeof(AM_MEDIA_TYPE)));
        if (!copy) return E_OUTOFMEMORY;
        std::memset(copy, 0, sizeof(AM_MEDIA_TYPE));
        HRESULT hr = CopyMediaTypeTo(copy, src);
        if (FAILED(hr)) {
            CoTaskMemFree(copy);
            return hr;
        }
        out->Reset(copy);
        return S_OK;
    }

    AM_MEDIA_TYPE *Get() const noexcept { return pmt_; }
    AM_MEDIA_TYPE *operator->() const noexcept { return pmt_; }
    explicit operator bool() const noexcept { return pmt_ != nullptr; }

private:
    AM_MEDIA_TYPE *pmt_ = nullptr;
};

class ScopedMediaType {
public:
    ScopedMediaType() noexcept = default;

    ScopedMediaType(const ScopedMediaType &) = delete;
    ScopedMediaType &operator=(const ScopedMediaType &) = delete;

    ScopedMediaType(ScopedMediaType &&other) noexcept : mt_(other.mt_), valid_(other.valid_) {
        std::memset(&other.mt_, 0, sizeof(other.mt_));
        other.valid_ = false;
    }

    ScopedMediaType &operator=(ScopedMediaType &&other) noexcept {
        if (this != &other) {
            Reset();
            mt_ = other.mt_;
            valid_ = other.valid_;
            std::memset(&other.mt_, 0, sizeof(other.mt_));
            other.valid_ = false;
        }
        return *this;
    }

    ~ScopedMediaType() noexcept { Reset(); }

    void Reset() noexcept {
        if (valid_) {
            FreeMediaTypeFields(mt_);
            std::memset(&mt_, 0, sizeof(mt_));
            valid_ = false;
        }
    }

    HRESULT CopyFrom(const AM_MEDIA_TYPE *src) noexcept {
        if (!src) return E_POINTER;
        AM_MEDIA_TYPE next{};
        HRESULT hr = CopyMediaTypeTo(&next, src);
        if (FAILED(hr)) return hr;
        Reset();
        mt_ = next;
        valid_ = true;
        return S_OK;
    }

    HRESULT CopyTo(AM_MEDIA_TYPE *dst) const noexcept {
        if (!dst) return E_POINTER;
        if (!valid_) return VFW_E_NOT_CONNECTED;
        return CopyMediaTypeTo(dst, &mt_);
    }

    HRESULT CloneAllocated(AM_MEDIA_TYPE **ppmt) const noexcept {
        if (!ppmt) return E_POINTER;
        *ppmt = nullptr;
        if (!valid_) return VFW_E_NOT_CONNECTED;
        ScopedMediaTypePtr copy;
        HRESULT hr = ScopedMediaTypePtr::CloneFrom(&mt_, &copy);
        if (FAILED(hr)) return hr;
        *ppmt = copy.Detach();
        return S_OK;
    }

    const AM_MEDIA_TYPE *Get() const noexcept { return valid_ ? &mt_ : nullptr; }
    bool IsValid() const noexcept { return valid_; }

private:
    AM_MEDIA_TYPE mt_{};
    bool valid_ = false;
};

#endif // AWACAST_RAII_ENABLE_DSHOW

} // namespace awacast
