# Linux packages

`regolith.desktop` is the desktop entry every Linux package installs. Its `Icon=regolith` matches the icons that
`scripts/gen_icons.py` makes from the logo, `assets/icon/regolith.svg` (REQ-VIS-7c):

    python3 scripts/gen_icons.py            # writes packaging/linux/icons/hicolor/<size>x<size>/apps/regolith.png
                                            # and packaging/linux/icons/hicolor/scalable/apps/regolith.svg

The generated icons are not committed. A package installs the `icons/hicolor` tree under `/usr/share/icons`.

Not done yet, and why:

- **AppImage, deb, rpm and the Nix flake.** Each needs a built binary, the icons above, and a clean install and
  uninstall on that system (DOD-9). They are not written here, because none of them can be built or tested in the
  authoring sandbox. The PDF engine decision (D120) adds one more file to ship.
- **Flatpak** is optional (section 11.2) and is not started.
