# Linux packages

`regolith.desktop` is the desktop entry every Linux package installs. Its `Icon=regolith` must match an icon
installed under the hicolor theme at `icons/hicolor/<size>x<size>/apps/regolith.png` and at
`icons/hicolor/scalable/apps/regolith.svg`.

Not done yet, and why:

- **Icons (REQ-VIS-7c).** The OS-mandated icon sizes must be generated at build time from one vector source. The
  repository has no vector application icon, only a test diagram under `test-vault/`. The owner supplies the source.
- **AppImage, deb, rpm and the Nix flake.** Each needs a built binary, the icon above, and a clean install and uninstall
  on that system (DOD-9). They are not written here, because none of them can be built or tested in this sandbox.
- **Flatpak** is optional (section 11.2) and is not started.
