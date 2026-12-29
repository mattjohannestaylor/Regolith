//! Embed the Regolith icon into the Windows executable resource table.
//!
//! GPUI's Windows backend (`gpui-pre-windows`) loads its window and taskbar icon from resource ID 1
//! of the executable (`LoadImageW(..., MAKEINTRESOURCE(1), IMAGE_ICON, ...)`). Without an embedded
//! ICON resource the window has the generic Windows icon. This script compiles an icon resource on
//! MSVC Windows targets with the Windows SDK's `rc.exe` and links it into the `regolith` binary.
//! The icon is taken from `packaging/windows/regolith.ico` when present, otherwise an ICO container
//! is built from the generated (gitignored) Linux PNG icons under `packaging/linux/icons/hicolor`
//! written by `scripts/gen_icons.py`. When `rc.exe` is unavailable the build emits a warning and
//! continues without the resource.
//!
//! Non-Windows targets do nothing.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").ok().as_deref() != Some("windows") {
        return;
    }
    if env::var("CARGO_CFG_TARGET_ENV").ok().as_deref() != Some("msvc") {
        println!(
            "cargo:warning=the Regolith icon resource is embedded for MSVC targets only; skipped"
        );
        return;
    }

    let manifest =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set"));
    let repo = manifest
        .parent()
        .and_then(Path::parent)
        .expect("crates/app lives under the repository root");
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set"));

    let explicit = repo.join("packaging").join("windows").join("regolith.ico");
    println!("cargo:rerun-if-changed={}", explicit.display());
    let icon = if explicit.is_file() {
        match fs::read(&explicit) {
            Ok(bytes) if !bytes.is_empty() => bytes,
            Ok(_) => {
                println!(
                    "cargo:warning={} is empty; the app icon is not embedded",
                    explicit.display()
                );
                return;
            }
            Err(error) => {
                println!(
                    "cargo:warning=could not read {}: {error}; the app icon is not embedded",
                    explicit.display()
                );
                return;
            }
        }
    } else {
        let icons = repo
            .join("packaging")
            .join("linux")
            .join("icons")
            .join("hicolor");
        println!("cargo:rerun-if-changed={}", icons.display());
        match ico_from_pngs(&icons) {
            Some(bytes) => bytes,
            None => {
                println!(
                    "cargo:warning=no Windows icon source found ({} or the Linux PNG icons); the app icon is not embedded",
                    explicit.display()
                );
                return;
            }
        }
    };

    let ico_path = out_dir.join("regolith.ico");
    let rc_path = out_dir.join("regolith_icon.rc");
    let res_path = out_dir.join("regolith_icon.res");
    if let Err(error) =
        fs::write(&ico_path, &icon).and_then(|()| fs::write(&rc_path, "1 ICON \"regolith.ico\"\n"))
    {
        println!("cargo:warning=could not write the icon resource source: {error}");
        return;
    }
    let Some(rc) = find_rc() else {
        println!(
            "cargo:warning=rc.exe was not found (set RC or install the Windows SDK); the app icon is not embedded"
        );
        return;
    };
    let status = Command::new(&rc)
        .current_dir(&out_dir)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_path)
        .status();
    match status {
        Ok(status) if status.success() && res_path.is_file() => {
            println!("cargo:rustc-link-arg-bins={}", res_path.display());
        }
        Ok(status) => println!(
            "cargo:warning={} failed ({status}); the app icon is not embedded",
            rc.display()
        ),
        Err(error) => println!(
            "cargo:warning=could not run {}: {error}; the app icon is not embedded",
            rc.display()
        ),
    }
}

/// Build an ICO container holding the generated (gitignored) Linux PNG icons (Vista+ ICO stores
/// PNG entries). The sizes read below come from the PNGs `scripts/gen_icons.py` writes; any
/// missing size is skipped.
fn ico_from_pngs(icons_dir: &Path) -> Option<Vec<u8>> {
    const SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256];
    let mut images: Vec<(u32, Vec<u8>)> = Vec::new();
    for size in SIZES {
        let path = icons_dir
            .join(format!("{size}x{size}"))
            .join("apps")
            .join("regolith.png");
        println!("cargo:rerun-if-changed={}", path.display());
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        if bytes.len() >= 8 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            images.push((*size, bytes));
        }
    }
    if images.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&u16::try_from(images.len()).ok()?.to_le_bytes());
    let mut offset = 6u32 + 16u32 * u32::try_from(images.len()).ok()?;
    for (size, bytes) in &images {
        let dimension = if *size >= 256 {
            0
        } else {
            u8::try_from(*size).ok()?
        };
        out.push(dimension);
        out.push(dimension);
        out.push(0);
        out.push(0);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        let length = u32::try_from(bytes.len()).ok()?;
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset = offset.checked_add(length)?;
    }
    for (_, bytes) in &images {
        out.extend_from_slice(bytes);
    }
    Some(out)
}

/// Find `rc.exe`: `RC` or `RC_<target>` overrides, then `PATH`, then the Windows 10/11 SDK folders.
fn find_rc() -> Option<PathBuf> {
    let existing = |path: PathBuf| path.is_file().then_some(path);
    if let Some(path) = env::var_os("RC").filter(|value| !value.is_empty()) {
        if let Some(found) = existing(PathBuf::from(path)) {
            return Some(found);
        }
    }
    if let Ok(target) = env::var("TARGET") {
        for key in [
            format!("RC_{target}"),
            format!("RC_{}", target.replace('-', "_")),
        ] {
            if let Some(path) = env::var_os(&key).filter(|value| !value.is_empty()) {
                if let Some(found) = existing(PathBuf::from(path)) {
                    return Some(found);
                }
            }
        }
    }
    if let Some(path) = env::var_os("PATH") {
        for dir in env::split_paths(&path) {
            if let Some(found) = existing(dir.join("rc.exe")) {
                return Some(found);
            }
        }
    }
    find_rc_in_windows_kit()
}

fn find_rc_in_windows_kit() -> Option<PathBuf> {
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x64",
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => return None,
    };
    let mut roots = Vec::new();
    if let Some(dir) = env::var_os("WindowsSdkDir").filter(|value| !value.is_empty()) {
        roots.push(PathBuf::from(dir).join("bin"));
    }
    for variable in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(dir) = env::var_os(variable).filter(|value| !value.is_empty()) {
            let root = PathBuf::from(dir)
                .join("Windows Kits")
                .join("10")
                .join("bin");
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
    }
    let mut best: Option<(Vec<u32>, PathBuf)> = None;
    for root in roots {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let version_dir = entry.path();
            if !version_dir.is_dir() {
                continue;
            }
            let Some(name) = version_dir.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let version: Vec<u32> = name
                .split('.')
                .map(str::parse::<u32>)
                .collect::<Result<_, _>>()
                .unwrap_or_default();
            if version.is_empty() {
                continue;
            }
            let candidate = version_dir.join(arch).join("rc.exe");
            if candidate.is_file()
                && best
                    .as_ref()
                    .is_none_or(|(newest, _)| version.as_slice() > newest.as_slice())
            {
                best = Some((version, candidate));
            }
        }
    }
    best.map(|(_, path)| path)
}
