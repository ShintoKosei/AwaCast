# Copyright & Third-Party Notices

## Project Copyright

- **AwaCast** — Modified and extended work:
  `Copyright (C) 2026 ShintoKosei`
- **Android-Webcam-Project** — Original upstream work:
  `Copyright (C) 2026 Soubhagyajit Borah`

This program is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version. See [LICENSE](LICENSE) for the full text.

---

## Third-Party Open-Source Components

### 1. OBS Studio (`obsproject/obs-studio`, GPL-2.0-or-later)
- Repository: https://github.com/obsproject/obs-studio
- Upstream Version / Commit: **`v33.0.3`** (`f2aa9ce69caa7239ef26660b5889de4f53d9880e`)
- License: **GNU General Public License v2.0 or later (`GPL-2.0-or-later`)**
- Adapted files in `native/dshow-vcam/` (de-branded, new GUIDs & shared memory name `AwaCastVideoQueue`, GPL §5(a) modification notices added):
  - `plugins/win-dshow/shared-memory-queue.h` → `native/dshow-vcam/shared-memory-queue.h`
  - `plugins/win-dshow/shared-memory-queue.c` → `native/dshow-vcam/shared-memory-queue.c`
  - `plugins/win-dshow/tiny-nv12-scale.h` → `native/dshow-vcam/tiny-nv12-scale.h`
  - `plugins/win-dshow/tiny-nv12-scale.c` → `native/dshow-vcam/tiny-nv12-scale.c`
  - `plugins/win-dshow/virtualcam-module/sleepto.h` → `native/dshow-vcam/sleepto.h`
  - `plugins/win-dshow/virtualcam-module/sleepto.c` → `native/dshow-vcam/sleepto.c`

### 2. MediaMTX (MIT License)
- Repository: https://github.com/bluenviron/mediamtx
- Copyright (c) bluenviron / MediaMTX contributors — Licensed under the MIT License (full license text bundled in `third_party/mediamtx/LICENSE` and Windows distribution packages).

### 3. FFmpeg (LGPL v2.1+ / GPL v2+)
- Website: https://ffmpeg.org/
- Copyright (c) the FFmpeg developers — Dynamically linked shared libraries (`avcodec`, `avformat`, `avutil`, `swscale`, `swresample`) bundled in Windows distribution packages.

### 4. RootEncoder (Apache-2.0 License)
- Repository: https://github.com/pedroSG94/RootEncoder
- Copyright (c) Pedro Sánchez — Licensed under the Apache License, Version 2.0.

### 5. Miuix / flutter_miuix (Apache-2.0 License)
- Repositories: https://github.com/compose-miuix-ui/miuix & https://github.com/sky24n/flutter_miuix
- Licensed under the Apache License, Version 2.0.
