#include "native_preview_texture.h"

#include <windows.h>

#include <chrono>
#include <cstring>
#include <new>
#include <utility>
#include <vector>

namespace {

constexpr uint32_t kMaxSafeDimension = 16384u;
constexpr size_t kMaxSafeSlotBytes = 64u * 1024u * 1024u;
constexpr size_t kMaxWin32ObjectNameChars = 32767u;
constexpr int kMaxCopyAttempts = 3;

bool Utf8ToWideStrict(const std::string& utf8, std::wstring* out) {
  if (!out || utf8.empty() || utf8.size() > kMaxWin32ObjectNameChars) {
    return false;
  }
  if (utf8.find('\0') != std::string::npos) {
    return false;
  }
  const int input_len = static_cast<int>(utf8.size());
  const int wide_len = ::MultiByteToWideChar(
      CP_UTF8, MB_ERR_INVALID_CHARS, utf8.data(), input_len, nullptr, 0);
  if (wide_len <= 0 ||
      static_cast<size_t>(wide_len) > kMaxWin32ObjectNameChars) {
    return false;
  }
  std::wstring result(static_cast<size_t>(wide_len), L'\0');
  const int converted = ::MultiByteToWideChar(
      CP_UTF8, MB_ERR_INVALID_CHARS, utf8.data(), input_len, result.data(),
      wide_len);
  if (converted != wide_len) {
    return false;
  }
  *out = std::move(result);
  return true;
}

uint32_t ReadVolatileU32(const uint32_t* ptr) {
  return *static_cast<const volatile uint32_t*>(ptr);
}

struct BufferPool {
  static constexpr size_t kMaxPooledBuffers = 3;

  std::mutex mu;
  std::vector<std::vector<uint8_t>> free_buffers;

  std::vector<uint8_t> Acquire(size_t byte_count) {
    std::vector<uint8_t> buf;
    {
      std::lock_guard<std::mutex> lock(mu);
      if (!free_buffers.empty()) {
        buf = std::move(free_buffers.back());
        free_buffers.pop_back();
      }
    }
    buf.resize(byte_count);
    return buf;
  }

  void Release(std::vector<uint8_t>&& buf) {
    if (buf.capacity() > kMaxSafeSlotBytes) {
      return;
    }
    std::lock_guard<std::mutex> lock(mu);
    if (free_buffers.size() < kMaxPooledBuffers) {
      free_buffers.push_back(std::move(buf));
    }
  }
};

}  // namespace

struct NativePreviewTexturePlugin::ShmMapping {
  HANDLE mapping = nullptr;
  HANDLE event = nullptr;
  const uint8_t* base = nullptr;
  size_t mapped_bytes = 0;
  // Validated immutable snapshot of `hdr->slot_capacity` to prevent TOCTOU.
  size_t slot_capacity = 0;

  ~ShmMapping() {
    if (base != nullptr) {
      ::UnmapViewOfFile(base);
      base = nullptr;
    }
    if (event != nullptr) {
      ::CloseHandle(event);
      event = nullptr;
    }
    if (mapping != nullptr) {
      ::CloseHandle(mapping);
      mapping = nullptr;
    }
  }

  static std::shared_ptr<ShmMapping> Open(const std::string& shm_name,
                                          const std::string& event_name,
                                          std::string* err_out) {
    std::wstring shm_w;
    std::wstring evt_w;
    if (!Utf8ToWideStrict(shm_name, &shm_w) ||
        !Utf8ToWideStrict(event_name, &evt_w)) {
      if (err_out) *err_out = "Invalid UTF-8 or empty SHM/event name";
      return nullptr;
    }

    auto m = std::make_shared<ShmMapping>();
    m->mapping = ::OpenFileMappingW(FILE_MAP_READ, FALSE, shm_w.c_str());
    if (!m->mapping) {
      if (err_out) *err_out = "OpenFileMappingW failed";
      return nullptr;
    }

    void* view = ::MapViewOfFile(m->mapping, FILE_MAP_READ, 0, 0, 0);
    if (!view) {
      if (err_out) *err_out = "MapViewOfFile failed";
      return nullptr;
    }
    m->base = static_cast<const uint8_t*>(view);

    MEMORY_BASIC_INFORMATION mbi{};
    if (::VirtualQuery(view, &mbi, sizeof(mbi)) == sizeof(mbi) &&
        mbi.State == MEM_COMMIT) {
      m->mapped_bytes = mbi.RegionSize;
    }
    if (m->mapped_bytes < sizeof(PreviewShmHeader)) {
      if (err_out) *err_out = "Mapped SHM smaller than header";
      return nullptr;
    }

    const auto* hdr = reinterpret_cast<const PreviewShmHeader*>(m->base);
    const uint32_t magic = ReadVolatileU32(&hdr->magic);
    const uint32_t version = ReadVolatileU32(&hdr->version);
    const uint32_t format = ReadVolatileU32(&hdr->format);
    if (magic != kPreviewShmMagic || version != kPreviewShmVersion ||
        format != kPreviewShmFormatRgba32) {
      if (err_out) *err_out = "Invalid SHM header magic/version/format";
      return nullptr;
    }

    const uint32_t raw_slot_cap = ReadVolatileU32(&hdr->slot_capacity);
    const size_t available_slot_bytes =
        m->mapped_bytes - sizeof(PreviewShmHeader);
    const size_t max_slot_cap = available_slot_bytes / kPreviewShmSlotCount;
    const size_t slot_cap = static_cast<size_t>(raw_slot_cap);
    if (slot_cap == 0 || slot_cap > kMaxSafeSlotBytes ||
        slot_cap > max_slot_cap) {
      if (err_out) *err_out = "Mapped SHM slot_capacity invalid or truncated";
      return nullptr;
    }
    m->slot_capacity = slot_cap;

    m->event = ::OpenEventW(SYNCHRONIZE, FALSE, evt_w.c_str());
    if (!m->event) {
      if (err_out) *err_out = "OpenEventW failed";
      return nullptr;
    }
    return m;
  }

  const PreviewShmHeader* header() const {
    return reinterpret_cast<const PreviewShmHeader*>(base);
  }
};

struct NativePreviewTexturePlugin::Session {
  struct PixelBufferLease {
    FlutterDesktopPixelBuffer buffer{};
    std::vector<uint8_t> pixels;
    std::weak_ptr<BufferPool> pool;
  };

  std::shared_ptr<ShmMapping> mapping;
  std::shared_ptr<BufferPool> buffer_pool = std::make_shared<BufferPool>();
  std::unique_ptr<flutter::TextureVariant> texture;
  int64_t texture_id = -1;
  HANDLE stop_event = nullptr;
  std::atomic<bool> stop{false};
  std::atomic<uint64_t> last_seq{0};
  std::atomic<double> fps{0.0};
  std::atomic<uint32_t> last_width{0};
  std::atomic<uint32_t> last_height{0};
  std::thread listener;

  ~Session() {
    StopListener();
    if (stop_event != nullptr) {
      ::CloseHandle(stop_event);
      stop_event = nullptr;
    }
  }

  const FlutterDesktopPixelBuffer* CopyPixelBuffer() {
    if (stop.load(std::memory_order_acquire)) {
      return nullptr;
    }
    auto m = mapping;
    if (!m || !m->base) return nullptr;
    const PreviewShmHeader* hdr = m->header();

    for (int attempt = 0; attempt < kMaxCopyAttempts; ++attempt) {
      if (stop.load(std::memory_order_acquire)) {
        return nullptr;
      }

      // Read frame_seq BEFORE active_slot to match publisher's Release ordering
      // (pixels + slot metadata -> active_slot -> frame_seq).
      const uint64_t seq1 = hdr->frame_seq.load(std::memory_order_acquire);
      if (seq1 == 0) return nullptr;

      const uint32_t slot = hdr->active_slot.load(std::memory_order_acquire);
      if (slot >= kPreviewShmSlotCount) return nullptr;

      const uint32_t w = ReadVolatileU32(&hdr->slot_width[slot]);
      const uint32_t h = ReadVolatileU32(&hdr->slot_height[slot]);
      const uint32_t stride = ReadVolatileU32(&hdr->slot_stride[slot]);
      if (w == 0 || h == 0 || w > kMaxSafeDimension || h > kMaxSafeDimension) {
        return nullptr;
      }

      const uint64_t expected_stride = static_cast<uint64_t>(w) * 4u;
      if (static_cast<uint64_t>(stride) != expected_stride) {
        return nullptr;
      }
      const uint64_t needed_u64 = expected_stride * static_cast<uint64_t>(h);
      if (needed_u64 == 0 ||
          needed_u64 > static_cast<uint64_t>(m->slot_capacity)) {
        return nullptr;
      }
      const size_t needed = static_cast<size_t>(needed_u64);
      const size_t offset =
          sizeof(PreviewShmHeader) +
          static_cast<size_t>(slot) * m->slot_capacity;
      if (offset > m->mapped_bytes || needed > m->mapped_bytes - offset) {
        return nullptr;
      }

      // Copy into an owned pooled buffer so SHM slot wraps, clear(), or
      // unmapping can never mutate or invalidate Flutter's in-flight buffer.
      std::vector<uint8_t> staging = buffer_pool->Acquire(needed);
      std::memcpy(staging.data(), m->base + offset, needed);
      std::atomic_thread_fence(std::memory_order_seq_cst);

      const uint64_t seq2 = hdr->frame_seq.load(std::memory_order_acquire);
      // In a 3-slot ring buffer, the publisher can only begin overwriting
      // `slot` once frame_seq advances by >= 2 beyond `seq1` (or resets to 0).
      if (seq2 < seq1 || (seq2 - seq1) > 1) {
        buffer_pool->Release(std::move(staging));
        continue;
      }

      auto* lease = new (std::nothrow) PixelBufferLease();
      if (!lease) {
        buffer_pool->Release(std::move(staging));
        return nullptr;
      }

      last_width.store(w, std::memory_order_relaxed);
      last_height.store(h, std::memory_order_relaxed);

      lease->pixels = std::move(staging);
      lease->pool = buffer_pool;
      lease->buffer.buffer = lease->pixels.data();
      lease->buffer.width = w;
      lease->buffer.height = h;
      lease->buffer.release_context = lease;
      lease->buffer.release_callback = [](void* ctx) {
        auto* expired = static_cast<PixelBufferLease*>(ctx);
        if (!expired) return;
        if (auto p = expired->pool.lock()) {
          p->Release(std::move(expired->pixels));
        }
        delete expired;
      };
      return &lease->buffer;
    }

    return nullptr;
  }

  void StopListener() {
    stop.store(true, std::memory_order_release);
    if (stop_event != nullptr) {
      ::SetEvent(stop_event);
    }
    if (listener.joinable() &&
        listener.get_id() != std::this_thread::get_id()) {
      listener.join();
    }
  }
};

NativePreviewTexturePlugin::NativePreviewTexturePlugin(
    flutter::FlutterEngine* engine) {
  if (!engine) return;
  auto* registrar_ref =
      engine->GetRegistrarForPlugin("NativePreviewTexturePlugin");
  if (!registrar_ref) return;
  auto* registrar =
      flutter::PluginRegistrarManager::GetInstance()
          ->GetRegistrar<flutter::PluginRegistrarWindows>(registrar_ref);
  if (!registrar) return;
  texture_registrar_ = registrar->texture_registrar();
  if (!registrar->messenger()) return;

  channel_ = std::make_unique<flutter::MethodChannel<flutter::EncodableValue>>(
      registrar->messenger(), "awacast/native_preview",
      &flutter::StandardMethodCodec::GetInstance());
  channel_->SetMethodCallHandler(
      [this](const flutter::MethodCall<flutter::EncodableValue>& call,
             std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>>
                 result) { HandleMethodCall(call, std::move(result)); });
}

NativePreviewTexturePlugin::~NativePreviewTexturePlugin() {
  if (channel_) {
    channel_->SetMethodCallHandler(nullptr);
    channel_.reset();
  }
  Detach();
  texture_registrar_ = nullptr;
}

void NativePreviewTexturePlugin::Detach() {
  std::shared_ptr<Session> old;
  {
    std::lock_guard<std::mutex> lock(session_mu_);
    old = std::move(session_);
  }
  if (!old) return;

  // Always stop and join the wait thread BEFORE unregistering so
  // MarkTextureFrameAvailable can never fire on a detached/dangling registrar.
  old->StopListener();
  if (texture_registrar_ && old->texture_id >= 0) {
    int64_t tid = old->texture_id;
    old->texture_id = -1;
    // Keep `old` (and its TextureVariant) alive until Flutter finishes
    // unregistering on the raster thread.
    texture_registrar_->UnregisterTexture(tid, [keep_alive = old]() {});
  }
}

void NativePreviewTexturePlugin::HandleMethodCall(
    const flutter::MethodCall<flutter::EncodableValue>& call,
    std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>> result) {
  const std::string& method = call.method_name();

  if (method == "attach") {
    if (!texture_registrar_) {
      result->Error("NO_REGISTRAR", "TextureRegistrar is unavailable");
      return;
    }
    const auto* args = std::get_if<flutter::EncodableMap>(call.arguments());
    if (!args) {
      result->Error("BAD_ARGS", "Expected map with shm_name and event_name");
      return;
    }
    auto shm_it = args->find(flutter::EncodableValue("shm_name"));
    auto evt_it = args->find(flutter::EncodableValue("event_name"));
    if (shm_it == args->end() || evt_it == args->end() ||
        !std::holds_alternative<std::string>(shm_it->second) ||
        !std::holds_alternative<std::string>(evt_it->second)) {
      result->Error("BAD_ARGS", "Missing shm_name or event_name");
      return;
    }

    const std::string& shm_name = std::get<std::string>(shm_it->second);
    const std::string& event_name = std::get<std::string>(evt_it->second);
    if (shm_name.empty() || event_name.empty()) {
      result->Error("BAD_ARGS", "Empty shm_name or event_name");
      return;
    }

    Detach();

    std::string err;
    auto mapping = ShmMapping::Open(shm_name, event_name, &err);
    if (!mapping) {
      result->Error("SHM_OPEN_FAILED", err);
      return;
    }

    auto sess = std::make_shared<Session>();
    sess->stop_event = ::CreateEventW(nullptr, TRUE, FALSE, nullptr);
    if (!sess->stop_event) {
      result->Error("EVENT_CREATE_FAILED", "CreateEventW failed");
      return;
    }
    sess->mapping = std::move(mapping);
    sess->texture = std::make_unique<flutter::TextureVariant>(
        flutter::PixelBufferTexture(
            [weak_sess = std::weak_ptr<Session>(sess)](
                size_t /*width*/, size_t /*height*/)
                -> const FlutterDesktopPixelBuffer* {
              auto s = weak_sess.lock();
              return s ? s->CopyPixelBuffer() : nullptr;
            }));

    sess->texture_id =
        texture_registrar_->RegisterTexture(sess->texture.get());
    if (sess->texture_id < 0) {
      result->Error("TEXTURE_REG_FAILED", "RegisterTexture failed");
      return;
    }

    // If a frame was already published before attach, trigger an immediate draw.
    uint64_t initial_seq =
        sess->mapping->header()->frame_seq.load(std::memory_order_acquire);
    if (initial_seq > 0) {
      sess->last_seq.store(initial_seq, std::memory_order_relaxed);
      texture_registrar_->MarkTextureFrameAvailable(sess->texture_id);
    }

    flutter::TextureRegistrar* registrar = texture_registrar_;
    const int64_t tid = sess->texture_id;
    sess->listener = std::thread([sess, registrar, tid]() {
      auto window_start = std::chrono::steady_clock::now();
      uint64_t window_frames = 0;
      HANDLE handles[2] = {sess->stop_event, sess->mapping->event};

      while (!sess->stop.load(std::memory_order_acquire)) {
        DWORD wait_res = ::WaitForMultipleObjects(2, handles, FALSE, 100);
        if (wait_res == WAIT_OBJECT_0 || wait_res == WAIT_FAILED ||
            sess->stop.load(std::memory_order_acquire)) {
          break;
        }
        uint64_t seq =
            sess->mapping->header()->frame_seq.load(std::memory_order_acquire);
        uint64_t prev = sess->last_seq.load(std::memory_order_relaxed);
        if (seq == 0) {
          sess->last_seq.store(0, std::memory_order_relaxed);
          sess->fps.store(0.0, std::memory_order_relaxed);
          sess->last_width.store(0, std::memory_order_relaxed);
          sess->last_height.store(0, std::memory_order_relaxed);
          window_frames = 0;
          window_start = std::chrono::steady_clock::now();
          continue;
        }
        if (seq != prev) {
          sess->last_seq.store(seq, std::memory_order_relaxed);
          if (!sess->stop.load(std::memory_order_acquire)) {
            registrar->MarkTextureFrameAvailable(tid);
          }
          window_frames += (seq > prev) ? (seq - prev) : 1;
        }

        auto now = std::chrono::steady_clock::now();
        double elapsed_ms =
            std::chrono::duration<double, std::milli>(now - window_start)
                .count();
        if (elapsed_ms >= 500.0) {
          double measured_fps = (window_frames * 1000.0) / elapsed_ms;
          sess->fps.store(measured_fps, std::memory_order_relaxed);
          window_frames = 0;
          window_start = now;
        } else if (wait_res == WAIT_TIMEOUT && window_frames == 0 &&
                   elapsed_ms >= 250.0) {
          sess->fps.store(0.0, std::memory_order_relaxed);
        }
      }
    });

    {
      std::lock_guard<std::mutex> lock(session_mu_);
      session_ = std::move(sess);
    }

    flutter::EncodableMap resp;
    resp[flutter::EncodableValue("texture_id")] = flutter::EncodableValue(tid);
    result->Success(flutter::EncodableValue(resp));
    return;
  }

  if (method == "detach") {
    Detach();
    result->Success(flutter::EncodableValue(true));
    return;
  }

  if (method == "stats") {
    std::shared_ptr<Session> s;
    {
      std::lock_guard<std::mutex> lock(session_mu_);
      s = session_;
    }
    flutter::EncodableMap resp;
    if (s) {
      resp[flutter::EncodableValue("attached")] = flutter::EncodableValue(true);
      resp[flutter::EncodableValue("texture_id")] =
          flutter::EncodableValue(s->texture_id);
      resp[flutter::EncodableValue("fps")] =
          flutter::EncodableValue(s->fps.load(std::memory_order_relaxed));
      resp[flutter::EncodableValue("frame_seq")] = flutter::EncodableValue(
          static_cast<int64_t>(s->last_seq.load(std::memory_order_relaxed)));
      resp[flutter::EncodableValue("width")] = flutter::EncodableValue(
          static_cast<int64_t>(s->last_width.load(std::memory_order_relaxed)));
      resp[flutter::EncodableValue("height")] = flutter::EncodableValue(
          static_cast<int64_t>(s->last_height.load(std::memory_order_relaxed)));
    } else {
      resp[flutter::EncodableValue("attached")] =
          flutter::EncodableValue(false);
      resp[flutter::EncodableValue("texture_id")] =
          flutter::EncodableValue(static_cast<int64_t>(-1));
      resp[flutter::EncodableValue("fps")] = flutter::EncodableValue(0.0);
      resp[flutter::EncodableValue("frame_seq")] =
          flutter::EncodableValue(static_cast<int64_t>(0));
      resp[flutter::EncodableValue("width")] =
          flutter::EncodableValue(static_cast<int64_t>(0));
      resp[flutter::EncodableValue("height")] =
          flutter::EncodableValue(static_cast<int64_t>(0));
    }
    result->Success(flutter::EncodableValue(resp));
    return;
  }

  result->NotImplemented();
}
