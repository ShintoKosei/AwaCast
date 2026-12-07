#include "native_preview_texture.h"

#include <windows.h>

#include <chrono>
#include <utility>

namespace {

std::wstring Utf8ToWide(const std::string& utf8) {
  if (utf8.empty()) return {};
  int len = MultiByteToWideChar(CP_UTF8, 0, utf8.data(),
                                static_cast<int>(utf8.size()), nullptr, 0);
  if (len <= 0) return {};
  std::wstring out(static_cast<size_t>(len), L'\0');
  MultiByteToWideChar(CP_UTF8, 0, utf8.data(), static_cast<int>(utf8.size()),
                      out.data(), len);
  return out;
}

}  // namespace

struct NativePreviewTexturePlugin::ShmMapping {
  HANDLE mapping = nullptr;
  HANDLE event = nullptr;
  const uint8_t* base = nullptr;
  size_t mapped_bytes = 0;

  ~ShmMapping() {
    if (base != nullptr) {
      UnmapViewOfFile(base);
    }
    if (event != nullptr) {
      CloseHandle(event);
    }
    if (mapping != nullptr) {
      CloseHandle(mapping);
    }
  }

  static std::shared_ptr<ShmMapping> Open(const std::string& shm_name,
                                          const std::string& event_name,
                                          std::string* err_out) {
    auto m = std::make_shared<ShmMapping>();
    std::wstring shm_w = Utf8ToWide(shm_name);
    std::wstring evt_w = Utf8ToWide(event_name);

    m->mapping = OpenFileMappingW(FILE_MAP_READ, FALSE, shm_w.c_str());
    if (!m->mapping) {
      if (err_out) *err_out = "OpenFileMappingW failed";
      return nullptr;
    }

    void* view = MapViewOfFile(m->mapping, FILE_MAP_READ, 0, 0, 0);
    if (!view) {
      if (err_out) *err_out = "MapViewOfFile failed";
      return nullptr;
    }
    m->base = static_cast<const uint8_t*>(view);

    MEMORY_BASIC_INFORMATION mbi{};
    if (VirtualQuery(view, &mbi, sizeof(mbi)) != 0) {
      m->mapped_bytes = mbi.RegionSize;
    }
    if (m->mapped_bytes < sizeof(PreviewShmHeader)) {
      if (err_out) *err_out = "Mapped SHM smaller than header";
      return nullptr;
    }

    const auto* hdr = reinterpret_cast<const PreviewShmHeader*>(m->base);
    if (hdr->magic != kPreviewShmMagic || hdr->version != kPreviewShmVersion ||
        hdr->format != kPreviewShmFormatRgba32) {
      if (err_out) *err_out = "Invalid SHM header magic/version/format";
      return nullptr;
    }

    const size_t expected_total =
        sizeof(PreviewShmHeader) +
        static_cast<size_t>(hdr->slot_capacity) * kPreviewShmSlotCount;
    if (hdr->slot_capacity == 0 || m->mapped_bytes < expected_total) {
      if (err_out) *err_out = "Mapped SHM truncated for 3 slots";
      return nullptr;
    }

    m->event = OpenEventW(SYNCHRONIZE, FALSE, evt_w.c_str());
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
    std::shared_ptr<ShmMapping> mapping;
  };

  std::shared_ptr<ShmMapping> mapping;
  std::unique_ptr<flutter::TextureVariant> texture;
  int64_t texture_id = -1;
  std::atomic<bool> stop{false};
  std::atomic<uint64_t> last_seq{0};
  std::atomic<double> fps{0.0};
  std::atomic<uint32_t> last_width{0};
  std::atomic<uint32_t> last_height{0};
  std::thread listener;

  const FlutterDesktopPixelBuffer* CopyPixelBuffer() {
    auto m = mapping;
    if (!m) return nullptr;
    const PreviewShmHeader* hdr = m->header();
    uint64_t seq = hdr->frame_seq.load(std::memory_order_acquire);
    if (seq == 0) return nullptr;

    uint32_t slot = hdr->active_slot.load(std::memory_order_acquire);
    if (slot >= kPreviewShmSlotCount) return nullptr;

    uint32_t w = hdr->slot_width[slot];
    uint32_t h = hdr->slot_height[slot];
    uint32_t stride = hdr->slot_stride[slot];
    if (w == 0 || h == 0 || stride != w * 4) return nullptr;

    size_t needed = static_cast<size_t>(stride) * static_cast<size_t>(h);
    if (needed > hdr->slot_capacity) return nullptr;

    const size_t offset =
        sizeof(PreviewShmHeader) +
        static_cast<size_t>(slot) * static_cast<size_t>(hdr->slot_capacity);
    if (offset + needed > m->mapped_bytes) return nullptr;

    last_width.store(w, std::memory_order_relaxed);
    last_height.store(h, std::memory_order_relaxed);

    auto* lease = new PixelBufferLease();
    lease->mapping = std::move(m);
    lease->buffer.buffer = lease->mapping->base + offset;
    lease->buffer.width = w;
    lease->buffer.height = h;
    lease->buffer.release_context = lease;
    lease->buffer.release_callback = [](void* ctx) {
      delete static_cast<PixelBufferLease*>(ctx);
    };
    return &lease->buffer;
  }

  void StopListener() {
    stop.store(true, std::memory_order_release);
    if (listener.joinable()) {
      listener.join();
    }
  }
};

NativePreviewTexturePlugin::NativePreviewTexturePlugin(
    flutter::FlutterEngine* engine) {
  auto* registrar_ref =
      engine->GetRegistrarForPlugin("NativePreviewTexturePlugin");
  auto* registrar =
      flutter::PluginRegistrarManager::GetInstance()
          ->GetRegistrar<flutter::PluginRegistrarWindows>(registrar_ref);
  texture_registrar_ = registrar->texture_registrar();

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
  }
  Detach();
}

void NativePreviewTexturePlugin::Detach() {
  std::shared_ptr<Session> old;
  {
    std::lock_guard<std::mutex> lock(session_mu_);
    old = std::move(session_);
  }
  if (!old) return;

  old->StopListener();
  if (texture_registrar_ && old->texture_id >= 0) {
    int64_t tid = old->texture_id;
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

    Detach();

    std::string err;
    auto mapping = ShmMapping::Open(shm_name, event_name, &err);
    if (!mapping) {
      result->Error("SHM_OPEN_FAILED", err);
      return;
    }

    auto sess = std::make_shared<Session>();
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
    sess->listener = std::thread([sess, registrar]() {
      auto window_start = std::chrono::steady_clock::now();
      uint64_t window_frames = 0;

      while (!sess->stop.load(std::memory_order_acquire)) {
        DWORD wait_res = WaitForSingleObject(sess->mapping->event, 100);
        if (sess->stop.load(std::memory_order_acquire)) {
          break;
        }
        uint64_t seq =
            sess->mapping->header()->frame_seq.load(std::memory_order_acquire);
        uint64_t prev = sess->last_seq.load(std::memory_order_relaxed);
        if (seq != prev && seq > 0) {
          sess->last_seq.store(seq, std::memory_order_relaxed);
          registrar->MarkTextureFrameAvailable(sess->texture_id);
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

    int64_t tid = sess->texture_id;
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
