#ifndef RUNNER_NATIVE_PREVIEW_TEXTURE_H_
#define RUNNER_NATIVE_PREVIEW_TEXTURE_H_

#include <flutter/flutter_engine.h>
#include <flutter/method_channel.h>
#include <flutter/plugin_registrar_windows.h>
#include <flutter/standard_method_codec.h>
#include <flutter/texture_registrar.h>

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <mutex>
#include <string>
#include <thread>

// Mirrors `PreviewShmHeader` in `core/src/preview_shm.rs`.
constexpr uint32_t kPreviewShmMagic = 0x50415741u;  // "AWAP"
constexpr uint32_t kPreviewShmVersion = 1u;
constexpr uint32_t kPreviewShmFormatRgba32 = 1u;
constexpr size_t kPreviewShmSlotCount = 3;

struct PreviewShmHeader {
  uint32_t magic;
  uint32_t version;
  uint32_t width;
  uint32_t height;
  uint32_t stride;
  uint32_t format;
  std::atomic<uint32_t> active_slot;
  uint32_t _pad0;
  std::atomic<uint64_t> frame_seq;
  uint32_t slot_capacity;
  uint32_t max_width;
  uint32_t max_height;
  uint32_t _pad1;
  uint32_t slot_width[kPreviewShmSlotCount];
  uint32_t slot_height[kPreviewShmSlotCount];
  uint32_t slot_stride[kPreviewShmSlotCount];
  uint32_t _pad2[9];
};

static_assert(sizeof(PreviewShmHeader) == 128,
              "PreviewShmHeader must be 128 bytes");
static_assert(std::atomic<uint32_t>::is_always_lock_free,
              "active_slot must be lock-free for cross-process SHM");
static_assert(std::atomic<uint64_t>::is_always_lock_free,
              "frame_seq must be lock-free for cross-process SHM");
static_assert(offsetof(PreviewShmHeader, magic) == 0, "magic offset mismatch");
static_assert(offsetof(PreviewShmHeader, version) == 4,
              "version offset mismatch");
static_assert(offsetof(PreviewShmHeader, width) == 8, "width offset mismatch");
static_assert(offsetof(PreviewShmHeader, height) == 12,
              "height offset mismatch");
static_assert(offsetof(PreviewShmHeader, stride) == 16,
              "stride offset mismatch");
static_assert(offsetof(PreviewShmHeader, format) == 20,
              "format offset mismatch");
static_assert(offsetof(PreviewShmHeader, active_slot) == 24,
              "active_slot offset mismatch");
static_assert(offsetof(PreviewShmHeader, frame_seq) == 32,
              "frame_seq offset mismatch");
static_assert(offsetof(PreviewShmHeader, slot_capacity) == 40,
              "slot_capacity offset mismatch");
static_assert(offsetof(PreviewShmHeader, max_width) == 44,
              "max_width offset mismatch");
static_assert(offsetof(PreviewShmHeader, max_height) == 48,
              "max_height offset mismatch");
static_assert(offsetof(PreviewShmHeader, slot_width) == 56,
              "slot_width offset mismatch");
static_assert(offsetof(PreviewShmHeader, slot_height) == 68,
              "slot_height offset mismatch");
static_assert(offsetof(PreviewShmHeader, slot_stride) == 80,
              "slot_stride offset mismatch");

class NativePreviewTexturePlugin {
 public:
  explicit NativePreviewTexturePlugin(flutter::FlutterEngine* engine);
  ~NativePreviewTexturePlugin();

  NativePreviewTexturePlugin(const NativePreviewTexturePlugin&) = delete;
  NativePreviewTexturePlugin& operator=(const NativePreviewTexturePlugin&) =
      delete;

  void Detach();

 private:
  struct ShmMapping;
  struct Session;

  void HandleMethodCall(
      const flutter::MethodCall<flutter::EncodableValue>& call,
      std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>> result);

  flutter::TextureRegistrar* texture_registrar_ = nullptr;
  std::unique_ptr<flutter::MethodChannel<flutter::EncodableValue>> channel_;
  std::mutex session_mu_;
  std::shared_ptr<Session> session_;
};

#endif  // RUNNER_NATIVE_PREVIEW_TEXTURE_H_
