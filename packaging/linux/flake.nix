# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Blended Sigmoid
#
# Regolith 0.5.10 for Nix. The PDFium shared library is deliberately NOT fetched or bundled here: it is
# a third-party binary and this repository does not redistribute it. At run time set
#   REGOLITH_PDFIUM=/path/to/libpdfium.so regolith ...
# (crates/pdf-core/src/pdfium_backend.rs reads that variable first). Without it the app is
# broken for PDFs and shows why (D159); there is no hayro fallback. `mkRegolith` also accepts
# `pdfiumLib = /path/to/dir/containing/lib/libpdfium.so;` to wrap the binary with that variable when
# building a private derivative.

{
  description = "Regolith, a local-first Markdown notebook with live blocks";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-25.11";
  };

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];

      forAllSystems = f:
        builtins.listToAttrs (map (system: {
          name = system;
          value = f system;
        }) systems);

      # Icons are generated, not committed; the combined LICENSE.md, which carries the generated
      # third-party notices, and the component licence files live in the source tree.
      # Drop build outputs and VCS metadata from the source.
      sourceTree = pkgs: pkgs.lib.cleanSourceWith {
        src = ./../..;
        filter = path: type:
          let base = builtins.baseNameOf path;
          in base != "target" && base != ".git" && base != "Logs"
             && base != "result" && base != "icons";
      };

      mkRegolith = { pkgs, pdfiumLib ? null }:
        let
          # sizes must match SIZES in scripts/gen_icons.py (checked by check_packages.py).
          iconSizes = [ 16 24 32 48 64 128 256 512 ];
          # crates/app/Cargo.toml: `window` enables app-ui/window, which pulls in GPUI's
          # Wayland/X11/font-kit backends and all three PDF backends. The default feature is empty.
          windowFlags = [ "-p" "regolith-markdown-app" "--features" "window" ];
        in
        pkgs.rustPlatform.buildRustPackage {
          pname = "regolith";
          version = "0.5.10";
          src = sourceTree pkgs;
          cargoLock.lockFile = ./../../Cargo.lock;
          cargoBuildFlags = windowFlags;

          # The acceptance tests are pending stubs at Gate 0 and fail on purpose; this builds the app.
          doCheck = false;

          nativeBuildInputs = with pkgs; [
            pkg-config
            cmake
            ninja
            python3
            librsvg # rsvg-convert, used by scripts/gen_icons.py
            makeWrapper
          ];

          # System libraries used by GPUI's window/wayland/x11/font-kit features. The exact set has
          # not been verified in the authoring sandbox; adjust for your distribution if linking fails.
          buildInputs = with pkgs; [
            wayland
            wayland-protocols
            libxkbcommon
            fontconfig
            freetype
            expat
            xorg.libX11
            xorg.libXcursor
            xorg.libXrandr
            xorg.libXi
            vulkan-loader
          ];

          preBuild = ''
            python3 scripts/gen_icons.py --out packaging/linux/icons
          '';

          postInstall = ''
            install -Dm644 packaging/linux/regolith.desktop $out/share/applications/regolith.desktop
            ${pkgs.lib.concatMapStrings (size: ''
              install -Dm644 packaging/linux/icons/hicolor/${toString size}x${toString size}/apps/regolith.png \
                $out/share/icons/hicolor/${toString size}x${toString size}/apps/regolith.png
            '') iconSizes}
            install -Dm644 packaging/linux/icons/hicolor/scalable/apps/regolith.svg \
              $out/share/icons/hicolor/scalable/apps/regolith.svg

            install -Dm644 LICENSE.md $out/share/doc/regolith/LICENSE.md
            install -Dm644 crates/app-ui/assets/fonts/LICENSE-CommitMono.txt $out/share/doc/regolith/LICENSE-CommitMono.txt
            if ! grep -qF -- "Cargo.lock sha256: $(sha256sum Cargo.lock | cut -d ' ' -f 1)" LICENSE.md; then
              echo "the notices in LICENSE.md are missing or made for another Cargo.lock: run scripts/gen_notices.py and include it in the source" >&2
              exit 1
            fi
          '' + pkgs.lib.optionalString (pdfiumLib != null) ''
            wrapProgram $out/bin/regolith --set REGOLITH_PDFIUM ${pdfiumLib}/lib/libpdfium.so
          '';

          meta = {
            description = "A local-first Markdown notebook with live blocks";
            license = pkgs.lib.licenses.agpl3Plus;
            platforms = [ "x86_64-linux" "aarch64-linux" ];
            mainProgram = "regolith";
          };
        };
    in
    {
      packages = forAllSystems (system: rec {
        default = regolith;
        regolith = mkRegolith { pkgs = nixpkgs.legacyPackages.${system}; };
      });

      devShells = forAllSystems (system: {
        default = (nixpkgs.legacyPackages.${system}).mkShell {
          packages = with nixpkgs.legacyPackages.${system}; [
            cargo
            rustc
            rustfmt
            clippy
            python3
            librsvg # rsvg-convert for gen_icons.py
            dpkg # dpkg-deb for build_deb.sh
            rpm # rpmbuild for regolith.spec
            pkg-config
            cmake
            ninja
            wayland
            wayland-protocols
            libxkbcommon
            fontconfig
            freetype
            xorg.libX11
            vulkan-loader
          ];
          shellHook = ''
            echo "Regolith: run 'python3 packaging/linux/check_packages.py' before packaging."
            echo "PDFium is not fetched; set REGOLITH_PDFIUM=/path/to/libpdfium.so when running the window."
          '';
        };
      });
    };
}
