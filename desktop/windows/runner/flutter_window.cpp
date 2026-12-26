#include "flutter_window.h"

#include <dwmapi.h>
#include <flutter/method_channel.h>
#include <flutter/standard_method_codec.h>
#include <optional>

#include "flutter/generated_plugin_registrant.h"

FlutterWindow::FlutterWindow(const flutter::DartProject& project)
    : project_(project) {}

FlutterWindow::~FlutterWindow() {}

bool FlutterWindow::OnCreate() {
  if (!Win32Window::OnCreate()) {
    return false;
  }

  RECT frame = GetClientArea();

  // The size here must match the window dimensions to avoid unnecessary surface
  // creation / destruction in the startup path.
  flutter_controller_ = std::make_unique<flutter::FlutterViewController>(
      frame.right - frame.left, frame.bottom - frame.top, project_);
  // Ensure that basic setup of the controller was successful.
  if (!flutter_controller_->engine() || !flutter_controller_->view()) {
    flutter_controller_.reset();
    return false;
  }
  RegisterPlugins(flutter_controller_->engine());
  native_preview_plugin_ = std::make_unique<NativePreviewTexturePlugin>(
      flutter_controller_->engine());
  SetChildContent(flutter_controller_->view()->GetNativeWindow());

  // Enable borderless custom titlebar with Windows 11 rounded corners & shadow
  HWND hwnd = GetHandle();
  MARGINS margins = {0, 0, 0, 1};
  DwmExtendFrameIntoClientArea(hwnd, &margins);
  DWORD corner_pref = 2;  // DWMWCP_ROUND
  DwmSetWindowAttribute(hwnd, 33 /* DWMWA_WINDOW_CORNER_PREFERENCE */,
                        &corner_pref, sizeof(corner_pref));
  SetWindowPos(hwnd, nullptr, 0, 0, 0, 0,
               SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);

  // Register native window + DWM accent color MethodChannel (zero plugin symlinks)
  window_channel_ =
      std::make_unique<flutter::MethodChannel<flutter::EncodableValue>>(
          flutter_controller_->engine()->messenger(), "awc/window",
          &flutter::StandardMethodCodec::GetInstance());
  window_channel_->SetMethodCallHandler(
      [this](const flutter::MethodCall<flutter::EncodableValue>& call,
             std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>>
                 result) {
        HWND h = GetHandle();
        const std::string& method = call.method_name();
        if (method == "startDragging") {
          if (h) {
            ReleaseCapture();
            SendMessage(h, WM_NCLBUTTONDOWN, HTCAPTION, 0);
          }
          result->Success();
        } else if (method == "minimize") {
          if (h) {
            ShowWindow(h, SW_MINIMIZE);
          }
          result->Success();
        } else if (method == "toggleMaximize") {
          if (h) {
            ShowWindow(h, IsZoomed(h) ? SW_RESTORE : SW_MAXIMIZE);
            result->Success(flutter::EncodableValue(IsZoomed(h) != 0));
          } else {
            result->Success(flutter::EncodableValue(false));
          }
        } else if (method == "isMaximized") {
          result->Success(flutter::EncodableValue(h != nullptr && IsZoomed(h) != 0));
        } else if (method == "close") {
          if (h) {
            PostMessage(h, WM_CLOSE, 0, 0);
          }
          result->Success();
        } else if (method == "getAccentColor") {
          DWORD color = 0xFF0D84FF;
          BOOL opaque = FALSE;
          if (SUCCEEDED(DwmGetColorizationColor(&color, &opaque))) {
            result->Success(
                flutter::EncodableValue(static_cast<int64_t>(color | 0xFF000000)));
          } else {
            result->Success(
                flutter::EncodableValue(static_cast<int64_t>(0xFF0D84FF)));
          }
        } else {
          result->NotImplemented();
        }
      });

  // Show window immediately for fast perceived cold start; Flutter paints into it on frame 0.
  this->Show();
  flutter_controller_->ForceRedraw();

  return true;
}

void FlutterWindow::OnDestroy() {
  if (window_channel_) {
    window_channel_->SetMethodCallHandler(nullptr);
    window_channel_.reset();
  }
  if (native_preview_plugin_) {
    native_preview_plugin_->Detach();
    native_preview_plugin_.reset();
  }
  if (flutter_controller_) {
    flutter_controller_ = nullptr;
  }

  Win32Window::OnDestroy();
}

LRESULT
FlutterWindow::MessageHandler(HWND hwnd, UINT const message,
                              WPARAM const wparam,
                              LPARAM const lparam) noexcept {
  // Give Flutter, including plugins, an opportunity to handle window messages.
  if (flutter_controller_) {
    std::optional<LRESULT> result =
        flutter_controller_->HandleTopLevelWindowProc(hwnd, message, wparam,
                                                      lparam);
    if (result) {
      return *result;
    }
  }

  switch (message) {
    case WM_NCCALCSIZE: {
      if (wparam == TRUE && lparam != 0) {
        auto* params = reinterpret_cast<NCCALCSIZE_PARAMS*>(lparam);
        if (IsZoomed(hwnd)) {
          HMONITOR mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
          MONITORINFO mi = {};
          mi.cbSize = sizeof(mi);
          if (GetMonitorInfo(mon, &mi)) {
            params->rgrc[0] = mi.rcWork;
          }
        }
        return 0;
      }
      break;
    }
    case WM_GETMINMAXINFO: {
      if (lparam != 0) {
        auto* mmi = reinterpret_cast<MINMAXINFO*>(lparam);
        mmi->ptMinTrackSize.x = 920;
        mmi->ptMinTrackSize.y = 620;
        return 0;
      }
      break;
    }
    case WM_FONTCHANGE:
      if (flutter_controller_ && flutter_controller_->engine()) {
        flutter_controller_->engine()->ReloadSystemFonts();
      }
      break;
  }

  return Win32Window::MessageHandler(hwnd, message, wparam, lparam);
}
