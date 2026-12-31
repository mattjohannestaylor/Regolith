# RPM spec for Regolith (owner order 2026-11-23, DOD-9).
#
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Blended Sigmoid
#
# Source preparation, done by the packager (this spec downloads nothing):
#   1. Make a source tarball regolith-<version>.tar.gz from the repository root. It must contain
#      LICENSE.md with the third-party notices generated with `python3 scripts/gen_notices.py`.
#   2. Put libpdfium.so next to this spec; it is Source1. Get it from the PDFium binaries release
#      (https://github.com/bblanchon/pdfium-binaries/releases), e.g. pdfium-linux-x64.tgz, and take
#      lib/libpdfium.so. Its licence is already in the tarball at
#      fixtures/pdf-corpus/PDFIUM-LICENSE.txt (BSD-3-Clause and Apache-2.0).
#   3. rpmbuild -ba packaging/linux/regolith.spec
#
# The binary is built here from source with the `window` feature of crates/app/Cargo.toml. Icons are
# generated in %build, so librsvg2-tools (rsvg-convert) is a build requirement.

%global appcrate regolith-markdown-app
%global pdfiumdir /usr/lib/regolith

Name:           regolith
Version:        0.6.5
Release:        1%{?dist}
Summary:        A local-first Markdown notebook with live blocks

License:        AGPL-3.0-or-later AND OFL-1.1 AND BSD-3-Clause AND Apache-2.0
Source0:        regolith-%{version}.tar.gz
Source1:        libpdfium.so
ExclusiveArch:  x86_64 aarch64

BuildRequires:  cargo
BuildRequires:  rust >= 1.94
BuildRequires:  python3
BuildRequires:  librsvg2-tools
BuildRequires:  pkgconf-pkg-config
Requires:       libxkbcommon
Requires:       fontconfig
Requires:       freetype

%description
Regolith keeps plain Markdown files in a folder and adds live-preview editing,
links, tasks, search, git-backed history, PDFs and images. The interface is
terminal-inspired and vector-only. PDF pages use PDFium; when its library is
absent the app reports why and has no hayro fallback.

%prep
%autosetup -n regolith-%{version}

%build
# `window` is the feature that pulls in GPUI's X11/Wayland/font-kit backends and
# the PDF backends (crates/app/Cargo.toml); without it the binary is headless.
cargo build --release -p %{appcrate} --features window
python3 scripts/gen_icons.py
test -f LICENSE.md || {
    echo "LICENSE.md is missing: run scripts/gen_notices.py before making the tarball" >&2
    exit 1
}
LOCK="$(sha256sum Cargo.lock | cut -d ' ' -f 1)"
grep -qF -- "Cargo.lock sha256: $LOCK" LICENSE.md || {
    echo "the notices in LICENSE.md were made for another Cargo.lock: run scripts/gen_notices.py before making the tarball" >&2
    exit 1
}

%install
install -Dpm 0755 target/release/regolith %{buildroot}%{_bindir}/regolith
# pdfium_backend.rs looks next to the executable first; this symlink lets the binary stay in %{_bindir}.
ln -s %{pdfiumdir}/libpdfium.so %{buildroot}%{_bindir}/libpdfium.so
install -Dpm 0755 %{SOURCE1} %{buildroot}%{pdfiumdir}/libpdfium.so
install -Dpm 0644 fixtures/pdf-corpus/PDFIUM-LICENSE.txt %{buildroot}%{pdfiumdir}/PDFIUM-LICENSE.txt

install -Dpm 0644 packaging/linux/regolith.desktop %{buildroot}%{_datadir}/applications/regolith.desktop
# Must match SIZES in scripts/gen_icons.py (also checked by packaging/linux/check_packages.py).
for size in 16 24 32 48 64 128 256 512; do
    install -Dpm 0644 \
        packaging/linux/icons/hicolor/${size}x${size}/apps/regolith.png \
        %{buildroot}%{_datadir}/icons/hicolor/${size}x${size}/apps/regolith.png
done
install -Dpm 0644 packaging/linux/icons/hicolor/scalable/apps/regolith.svg \
    %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/regolith.svg

install -Dpm 0644 LICENSE.md %{buildroot}%{_datadir}/doc/regolith/LICENSE.md
install -Dpm 0644 crates/app-ui/assets/fonts/LICENSE-CommitMono.txt %{buildroot}%{_datadir}/doc/regolith/LICENSE-CommitMono.txt

%post
update-desktop-database %{_datadir}/applications >/dev/null 2>&1 || :
gtk-update-icon-cache -q -t -f %{_datadir}/icons/hicolor >/dev/null 2>&1 || :

%postun
update-desktop-database %{_datadir}/applications >/dev/null 2>&1 || :
gtk-update-icon-cache -q -t -f %{_datadir}/icons/hicolor >/dev/null 2>&1 || :

%files
%license %{_datadir}/doc/regolith/LICENSE.md
%license %{_datadir}/doc/regolith/LICENSE-CommitMono.txt
%license %{pdfiumdir}/PDFIUM-LICENSE.txt
%{_bindir}/regolith
%{_bindir}/libpdfium.so
%{_datadir}/applications/regolith.desktop
%{_datadir}/icons/hicolor/*/apps/regolith.png
%{_datadir}/icons/hicolor/scalable/apps/regolith.svg
%dir %{pdfiumdir}
%{pdfiumdir}/libpdfium.so

%changelog
* Thu Dec 31 2026 Blended Sigmoid - 0.6.5-1
- Release 0.6.5: owner-reported UI fixes (top row, AppImage icon registration, outline H1-H6 levels, draw.io/Canvas toolbars, Mermaid connection editing, Markdown live-preview source reveal); see docs/changelogs/0.6.5_changelog.md.
* Thu Dec 31 2026 Blended Sigmoid - 0.6.4-1
- Release 0.6.4: fixture canvas sample edge fix and version bump for GitHub Actions validation and release candidate artifacts; see docs/changelogs/0.6.4_changelog.md.

* Thu Dec 31 2026 Blended Sigmoid - 0.6.3-1
- Release 0.6.3: distinct extracted folder names per release channel, format menu Open/New rows, folder New submenu with every standalone filetype, `.mermaid` new files with `.mmd` compatibility, hard button/menu-title borders, complete test vault samples and coverage; see docs/changelogs/0.6.3_changelog.md.

* Wed Dec 30 2026 Blended Sigmoid - 0.6.2-1
- Release 0.6.2: poll the clipboard readback for the portal destination and tolerate a normalized folder path so folder-chooser typing is verified without false failures; see docs/changelogs/0.6.2_changelog.md.

* Wed Dec 30 2026 Blended Sigmoid - 0.6.1-1
- Release 0.6.1: validation fixes, XTEST anchors/markers and refreshed reference captures, five-shard release artifact tests, clippy fixes and verified portal destination typing; see docs/changelogs/0.6.1_changelog.md.

* Wed Dec 30 2026 Blended Sigmoid - 0.6.0-1
- Release 0.6.0: fold inline diagram editing, new filetypes, AppImage deep-path launch fix, git detection fallback, menu/Save As and toolbar/Find rework into the re-versioned 0.1.x-0.5.x history; see docs/changelogs/0.6.0_changelog.md.

* Tue Dec 29 2026 Blended Sigmoid - 0.5.12-1
- Release 0.5.12: take the initial X11 window title from the message catalog so the window-code audit passes; see docs/changelogs/0.5.12_changelog.md.

* Tue Dec 29 2026 Blended Sigmoid - 0.5.11-1
- Release 0.5.11: set the initial X11 window title so sway applies the borderless rule on every sway version; see docs/changelogs/0.5.11_changelog.md.

* Tue Dec 29 2026 Blended Sigmoid - 0.5.10-1
- Release 0.5.10: GitHub Actions fixes, grouped third-party notices, XTEST decoration-free reference captures; see docs/changelogs/0.5.10_changelog.md.

* Mon Dec 28 2026 Blended Sigmoid - 0.5.9-1
- Release 0.5.9: manual-only Tests and Release workflows, AppImage release reinstated beside the tarball, LICENSE.md notices compacted, zbus 5.19.1, vault fixture moved; see docs/changelogs/0.5.9_changelog.md.

* Mon Dec 28 2026 Blended Sigmoid - 0.5.7-1
- Release 0.5.7: new tarball layout and single LICENSE.md (D372, D373); see docs/changelogs/0.5.7_changelog.md.

* Mon Dec 28 2026 Blended Sigmoid - 0.5.6-1
- Release 0.5.6: AGPL-3.0-or-later licence (D369); see docs/changelogs/0.5.6_changelog.md.

* Tue Dec 22 2026 Blended Sigmoid - 0.5.0-1
- Release 0.5.0: see docs/changelogs/0.5.0_changelog.md (D360).

* Wed Dec 09 2026 Blended Sigmoid - 0.4.2-1
- Release 0.4.2: version history rebuilt (D268); see docs/changelogs/0.4.2_changelog.md.

* Mon Dec 07 2026 Blended Sigmoid - 0.4.1-1
- Release 0.4.1: see docs/changelogs/0.4.1_changelog.md.

* Sun Nov 22 2026 Blended Sigmoid - 0.4.0-1
- Linux package: built binary, desktop entry, icons, licences and PDFium library.
