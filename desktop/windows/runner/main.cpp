#include <flutter/dart_project.h>
#include <flutter/flutter_view_controller.h>
#include <windows.h>

#include "flutter_window.h"
#include "utils.h"

namespace {

struct ScopedWin32Handle {
  HANDLE handle = nullptr;
  ~ScopedWin32Handle() { Reset(); }
  void Reset(HANDLE next = nullptr) {
    if (handle != nullptr) {
      ::CloseHandle(handle);
    }
    handle = next;
  }
};

struct ScopedComApartment {
  HRESULT hr = E_FAIL;
  explicit ScopedComApartment(DWORD coinit)
      : hr(::CoInitializeEx(nullptr, coinit)) {}
  ~ScopedComApartment() {
    if (SUCCEEDED(hr)) {
      ::CoUninitialize();
    }
  }
};

}  // namespace

int APIENTRY wWinMain(_In_ HINSTANCE instance, _In_opt_ HINSTANCE prev,
                      _In_ wchar_t *command_line, _In_ int show_command) {
  // Attach to console when present (e.g., 'flutter run') or create a
  // new console when running with a debugger.
  if (!::AttachConsole(ATTACH_PARENT_PROCESS) && ::IsDebuggerPresent()) {
    CreateAndAttachConsole();
  }

  // Assign this process to a Job Object with KILL_ON_JOB_CLOSE so all child
  // processes (awacast-core.exe, mediamtx.exe) are automatically terminated by
  // the Windows kernel on WM_CLOSE, Alt+F4, or unexpected crash.
  ScopedWin32Handle child_job;
  child_job.Reset(::CreateJobObjectW(nullptr, nullptr));
  if (child_job.handle != nullptr) {
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION job_info = {};
    job_info.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if (!::SetInformationJobObject(child_job.handle,
                                   JobObjectExtendedLimitInformation, &job_info,
                                   sizeof(job_info)) ||
        !::AssignProcessToJobObject(child_job.handle, ::GetCurrentProcess())) {
      child_job.Reset();
    }
  }

  // Initialize COM, so that it is available for use in the library and/or
  // plugins. Cleaned up deterministically on every return path.
  ScopedComApartment com_scope(COINIT_APARTMENTTHREADED);

  flutter::DartProject project(L"data");

  std::vector<std::string> command_line_arguments =
      GetCommandLineArguments();

  project.set_dart_entrypoint_arguments(std::move(command_line_arguments));

  FlutterWindow window(project);
  Win32Window::Point origin(60, 40);
  Win32Window::Size size(1220, 780);
  if (!window.Create(L"AwaCast", origin, size)) {
    return EXIT_FAILURE;
  }
  window.SetQuitOnClose(true);

  ::MSG msg;
  while (::GetMessage(&msg, nullptr, 0, 0)) {
    ::TranslateMessage(&msg);
    ::DispatchMessage(&msg);
  }

  return EXIT_SUCCESS;
}
