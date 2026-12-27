//! Blur installation detection and de-elevated launch.

use std::path::{Path, PathBuf};

/// A real Blur.exe is ~29 MB; anything tiny is not the game.
const MIN_BLUR_SIZE: u64 = 5 * 1024 * 1024;

pub fn validate_blur(path: &Path) -> Result<(), String> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if !name.eq_ignore_ascii_case("blur.exe") {
        return Err("Select Blur.exe (the game executable).".into());
    }
    let meta = std::fs::metadata(path).map_err(|_| "File does not exist.".to_string())?;
    if !meta.is_file() {
        return Err("That path is not a file.".into());
    }
    if meta.len() < MIN_BLUR_SIZE {
        return Err("That Blur.exe looks too small; choose the installed game.".into());
    }
    Ok(())
}

pub fn detect() -> Option<PathBuf> {
    let mut candidates = Vec::new();

    #[cfg(windows)]
    {
        candidates.extend(from_registry());
        candidates.extend(from_steam());
    }
    candidates.extend(known_paths());

    candidates.into_iter().find(|p| validate_blur(p).is_ok())
}

#[cfg(windows)]
fn from_registry() -> Vec<PathBuf> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
    use winreg::RegKey;

    let roots = [
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];
    let mut out = Vec::new();
    for (root, sub) in roots {
        let Ok(key) = RegKey::predef(root).open_subkey_with_flags(sub, KEY_READ) else {
            continue;
        };
        for name in key.enum_keys().flatten() {
            let Ok(entry) = key.open_subkey_with_flags(&name, KEY_READ) else {
                continue;
            };
            let display: String = entry.get_value("DisplayName").unwrap_or_default();
            if !display.to_ascii_lowercase().contains("blur") {
                continue;
            }
            let icon: String = entry.get_value("DisplayIcon").unwrap_or_default();
            if let Some(p) = parse_display_icon(&icon) {
                out.push(p);
            }
            if let Ok(loc) = entry.get_value::<String, _>("InstallLocation") {
                if !loc.trim().is_empty() {
                    out.push(PathBuf::from(loc.trim()).join("Blur.exe"));
                }
            }
        }
    }
    out
}

#[cfg(windows)]
fn parse_display_icon(value: &str) -> Option<PathBuf> {
    let v = value.trim().trim_matches('"');
    let v = v.split(',').next().unwrap_or(v).trim_matches('"');
    if v.to_ascii_lowercase().ends_with("blur.exe") {
        Some(PathBuf::from(v))
    } else {
        None
    }
}

#[cfg(windows)]
fn from_steam() -> Vec<PathBuf> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let mut out = Vec::new();
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Valve\Steam") else {
        return out;
    };
    let Ok(steam) = key.get_value::<String, _>("SteamPath") else {
        return out;
    };
    let steam = PathBuf::from(steam.replace('/', "\\"));
    let mut libraries = vec![steam.clone()];
    let vdf = steam.join("steamapps").join("libraryfolders.vdf");
    if let Ok(text) = std::fs::read_to_string(vdf) {
        for line in text.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("\"path\"") {
                let rest = rest.trim().trim_matches('"');
                if !rest.is_empty() {
                    libraries.push(PathBuf::from(rest.replace("\\\\", "\\")));
                }
            }
        }
    }
    for lib in libraries {
        for folder in ["Blur", "Blur(TM)", "Blur (TM)"] {
            out.push(
                lib.join("steamapps")
                    .join("common")
                    .join(folder)
                    .join("Blur.exe"),
            );
        }
    }
    out
}

fn known_paths() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let roots = [
        std::env::var("ProgramFiles(x86)").ok(),
        std::env::var("ProgramFiles").ok(),
        Some(r"C:\".to_string()),
        Some(r"D:\".to_string()),
        Some(r"E:\".to_string()),
    ];
    for root in roots.into_iter().flatten() {
        let root = PathBuf::from(root);
        for rel in [
            r"Activision\Blur\Blur.exe",
            r"Games\Blur\Blur.exe",
            r"Blur\Blur.exe",
            r"Steam\steamapps\common\Blur\Blur.exe",
            r"SteamLibrary\steamapps\common\Blur\Blur.exe",
        ] {
            out.push(root.join(rel));
        }
    }
    out
}

/// Launch through Explorer so an elevated launcher does not elevate the game.
///
/// The game is started from a shortcut rather than by handing `Blur.exe` to
/// Explorer directly: Explorer would give the game Explorer's working
/// directory, and Blur (2010) loads assets relative to its install folder and
/// quits immediately when that is wrong. A shortcut carries the folder.
pub fn launch(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Ok(lnk) = create_shortcut(path) {
            if std::process::Command::new("explorer.exe")
                .arg(&lnk)
                .creation_flags(0)
                .spawn()
                .is_ok()
            {
                return Ok(());
            }
        }

        // Fallback keeps the working directory but inherits elevation.
        use windows::core::{HSTRING, PCWSTR};
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let file = HSTRING::from(path.to_string_lossy().into_owned());
        let dir = path
            .parent()
            .map(|d| HSTRING::from(d.to_string_lossy().into_owned()));
        let dir_ptr = match dir.as_ref() {
            Some(d) => PCWSTR(d.as_ptr()),
            None => PCWSTR(std::ptr::null()),
        };
        let ret = unsafe {
            ShellExecuteW(
                None,
                windows::core::w!("open"),
                &file,
                None,
                dir_ptr,
                SW_SHOWNORMAL,
            )
        };
        if ret.0 as isize > 32 {
            Ok(())
        } else {
            Err("Windows could not launch Blur.exe.".into())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("Blur can only be launched on Windows.".into())
    }
}

/// Build a temporary .lnk that points at Blur with its install folder as the
/// working directory. Explorer executes shortcuts at the user's integrity
/// level, so this also keeps the elevated launcher from elevating the game.
#[cfg(windows)]
fn create_shortcut(path: &Path) -> Result<PathBuf, String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};

    let dir = path
        .parent()
        .ok_or_else(|| "Blur.exe has no parent folder.".to_string())?;
    let lnk = std::env::temp_dir().join("BlurOnline-launch.lnk");
    let path_w = HSTRING::from(path.to_string_lossy().into_owned());
    let dir_w = HSTRING::from(dir.to_string_lossy().into_owned());
    let lnk_w = HSTRING::from(lnk.to_string_lossy().into_owned());

    unsafe {
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let written = write_shortcut(&path_w, &dir_w, &lnk_w);
        if initialized {
            CoUninitialize();
        }
        written?;
    }
    Ok(lnk)
}

#[cfg(windows)]
unsafe fn write_shortcut(
    path: &windows::core::HSTRING,
    dir: &windows::core::HSTRING,
    lnk: &windows::core::HSTRING,
) -> Result<(), String> {
    use windows::core::Interface;
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
        .map_err(|e| format!("could not create a launch shortcut: {e}"))?;
    link.SetPath(path)
        .map_err(|e| format!("shortcut target: {e}"))?;
    link.SetWorkingDirectory(dir)
        .map_err(|e| format!("shortcut folder: {e}"))?;
    let _ = link.SetIconLocation(path, 0);
    let file: IPersistFile = link.cast().map_err(|e| format!("shortcut: {e}"))?;
    file.Save(lnk, true)
        .map_err(|e| format!("could not write the launch shortcut: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_wrong_file_name() {
        let p = Path::new("/tmp/not-blur.exe");
        assert!(validate_blur(p).is_err());
    }
}
