## Runtime_Dependencies (Linux)
libxcb
libxkbcommon
libxkbcommon-x11
libwayland-client
libwayland-egl
libglvnd-egl
vulkan-loader
mesa-vulkan-drivers
git
---
## Runtime_Dependencies (Windows 11 x64)
Windows 11 x64 with the Microsoft Visual C++ runtime (the portable zip ships `Bin/pdfium.dll`; no Linux libraries or Vulkan loader are needed by the packaged application)
---
## Build_Dependencies (Linux)
cargo
rust
python3
librsvg2-tools
pkgconf-pkg-config
cmake
make
gcc
gcc-c++
libxkbcommon-devel
libxkbcommon-x11-devel
libxcb-devel
fontconfig-devel
freetype-devel
---
## Build_Dependencies (Windows 11 x64)
cargo
rust (MSVC toolchain)
Visual Studio C++ build tools with the Windows 10/11 SDK (including `rc.exe` and `fxc.exe`)
python3
ImageMagick (for `scripts/gen_icons.py`)
Git for Windows with `tar.exe`
