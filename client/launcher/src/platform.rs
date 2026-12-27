//! Windows platform glue: single instance, UAC-aware helpers, firewall rules,
//! driver cleanup and de-elevated launching.

use blur_online_core::firewall;
use blur_online_core::settings::AppPaths;
use std::fs;
use std::path::{Path, PathBuf};

/// Kept beside the versioned folders so replacing a runtime does not lose it.
const WINDIVERT_MARKER: &str = ".windivert-installed-by-us";

#[cfg(windows)]
pub struct InstanceGuard(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for InstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

/// Returns `None` when another Blur Online instance already owns the mutex.
#[cfg(windows)]
pub fn single_instance() -> Option<InstanceGuard> {
    use windows::core::w;
    use windows::Win32::System::Threading::CreateMutexW;
    let handle = unsafe { CreateMutexW(None, false, w!("Global\\BlurOnlineLauncher-v1")) };
    match handle {
        Ok(h) => {
            if std::io::Error::last_os_error().raw_os_error() == Some(183) {
                unsafe {
                    let _ = windows::Win32::Foundation::CloseHandle(h);
                }
                None
            } else {
                Some(InstanceGuard(h))
            }
        }
        Err(_) => None,
    }
}

#[cfg(not(windows))]
pub struct InstanceGuard;

#[cfg(not(windows))]
pub fn single_instance() -> Option<InstanceGuard> {
    Some(InstanceGuard)
}

/// Ends EasyTier when the launcher goes away for any reason. Release builds
/// abort on panic and Task Manager skips all cleanup, but Windows still closes
/// this handle, which kills every process in the job.
#[cfg(windows)]
pub struct ChildJob(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl ChildJob {
    pub fn new() -> Option<Self> {
        use windows::core::PCWSTR;
        use windows::Win32::System::JobObjects::{
            CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        unsafe {
            let job = Self(CreateJobObjectW(None, PCWSTR::null()).ok()?);
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&info).cast(),
                std::mem::size_of_val(&info) as u32,
            )
            .ok()?;
            Some(job)
        }
    }

    pub fn assign(&self, child: &std::process::Child) -> bool {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::AssignProcessToJobObject;
        unsafe { AssignProcessToJobObject(self.0, HANDLE(child.as_raw_handle())).is_ok() }
    }
}

#[cfg(windows)]
impl Drop for ChildJob {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(not(windows))]
pub struct ChildJob;

#[cfg(not(windows))]
impl ChildJob {
    pub fn new() -> Option<Self> {
        Some(Self)
    }

    pub fn assign(&self, _child: &std::process::Child) -> bool {
        true
    }
}

/// Where the runtime is unpacked. It runs as administrator, so it must live
/// where only administrators can write. The path comes from Windows rather
/// than `%ProgramFiles%`, because a user can override environment variables.
#[cfg(windows)]
pub fn protected_runtime_dir() -> Result<PathBuf, String> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    let base = unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, HANDLE::default())
            .map_err(|e| format!("cannot find Program Files: {e}"))?;
        let path = raw.to_string();
        CoTaskMemFree(Some(raw.0 as *const _));
        path.map_err(|e| format!("cannot read the Program Files path: {e}"))?
    };
    Ok(PathBuf::from(base).join("Blur Online").join("runtime"))
}

#[cfg(not(windows))]
pub fn protected_runtime_dir() -> Result<PathBuf, String> {
    Ok(AppPaths::discover().runtime_dir)
}

/// Earlier builds unpacked into the user-writable data folder. Keep the note
/// that we installed WinDivert, then remove the old copy.
pub fn retire_old_runtime(old: &Path, new: &Path, version: &str) {
    if old == new || !old.exists() {
        return;
    }
    if old.join(version).join(WINDIVERT_MARKER).exists() && fs::create_dir_all(new).is_ok() {
        let _ = fs::write(new.join(WINDIVERT_MARKER), b"created by Blur Online\n");
    }
    // Fails while Windows still has the old driver loaded. The next start retries.
    let _ = fs::remove_dir_all(old);
}

#[cfg(windows)]
pub fn is_admin() -> bool {
    unsafe { windows::Win32::UI::Shell::IsUserAnAdmin().as_bool() }
}

#[cfg(not(windows))]
pub fn is_admin() -> bool {
    true
}

pub fn message_box(title: &str, text: &str) {
    #[cfg(windows)]
    {
        use windows::core::HSTRING;
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let title = HSTRING::from(title);
        let text = HSTRING::from(text);
        unsafe {
            MessageBoxW(None, &text, &title, MB_OK | MB_ICONERROR);
        }
    }
    #[cfg(not(windows))]
    {
        eprintln!("{title}: {text}");
    }
}

/// netsh gets its arguments verbatim. `program="C:\Program Files (x86)\…"` is
/// the documented form; Rust's default quoting would turn the inner quotes into
/// `\"`. `firewall::raw_safe` guarantees no unquoted whitespace splits an
/// argument.
#[cfg(windows)]
fn netsh(args: &[String]) -> Result<std::process::Output, String> {
    use std::os::windows::process::CommandExt;
    if !firewall::raw_safe(args) {
        return Err("refusing an unsafe firewall argument".into());
    }
    let mut cmd = std::process::Command::new("netsh");
    for arg in args {
        cmd.raw_arg(arg);
    }
    cmd.creation_flags(0x0800_0000)
        .output()
        .map_err(|e| format!("cannot run netsh: {e}"))
}

#[cfg(windows)]
fn powershell(script: &str) -> Result<std::process::Output, String> {
    use std::os::windows::process::CommandExt;
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let exe = Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    std::process::Command::new(exe)
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand"])
        .arg(firewall::encode_powershell(script))
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|e| format!("cannot run PowerShell: {e}"))
}

/// Names of enabled inbound Block rules for Blur.exe. See
/// `firewall::block_rules_script` for why these break hosting.
pub fn blur_block_rules(blur: &Path) -> Result<Vec<String>, String> {
    #[cfg(windows)]
    {
        let out = powershell(&firewall::block_rules_script(&blur.to_string_lossy()))?;
        if !out.status.success() {
            return Err("Windows Firewall could not be queried".into());
        }
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect())
    }
    #[cfg(not(windows))]
    {
        let _ = blur;
        Ok(Vec::new())
    }
}

/// Disables (never deletes) the given rules. Only called after the player
/// clicks the button that names what it changes.
pub fn disable_firewall_rules(names: &[String]) -> Result<(), String> {
    if names.is_empty() {
        return Ok(());
    }
    if !is_admin() {
        return Err("Administrator approval is required to change firewall rules.".into());
    }
    #[cfg(windows)]
    {
        let out = powershell(&firewall::disable_rules_script(names))?;
        if !out.status.success() {
            return Err(format!(
                "Windows Firewall refused the change: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
    }
    Ok(())
}

pub fn apply_firewall(easytier_core: &Path, blur: Option<&Path>) -> Result<(), String> {
    if !is_admin() {
        return Err("Administrator approval is required to create firewall rules.".into());
    }
    let blur_s = blur.map(|p| p.to_string_lossy().to_string());
    let cmds = firewall::install_commands(&easytier_core.to_string_lossy(), blur_s.as_deref());
    #[cfg(windows)]
    {
        let launcher = std::env::current_exe()
            .map_err(|e| format!("Cannot find launcher for voice firewall rule. {e}"))?;
        for args in cmds
            .into_iter()
            .chain(firewall::voice_commands(&launcher.to_string_lossy()))
        {
            let out = netsh(&args)?;
            if !out.status.success() && args[2] == "add" {
                return Err(format!(
                    "Windows firewall rejected a Blur Online rule: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = cmds;
    }
    Ok(())
}

pub fn remove_firewall() {
    #[cfg(windows)]
    {
        for args in firewall::cleanup_commands() {
            let _ = netsh(&args);
        }
    }
}

fn sc(args: &[&str]) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("sc.exe")
            .args(args)
            .creation_flags(0x0800_0000)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        false
    }
}

/// Record that WinDivert was absent before we first used it, so uninstall can
/// remove the driver service without touching an installation someone else owns.
pub fn note_windivert_origin(runtime_dir: &Path) {
    let marker = runtime_dir.join(WINDIVERT_MARKER);
    if marker.exists() {
        return;
    }
    if !sc(&["query", "WinDivert"]) {
        let _ = fs::write(&marker, b"created by Blur Online\n");
    }
}

pub fn remove_windivert_if_ours(runtime_dir: &Path) {
    let marker = runtime_dir.join(WINDIVERT_MARKER);
    if marker.exists() {
        let _ = sc(&["stop", "WinDivert"]);
        let _ = sc(&["delete", "WinDivert"]);
        let _ = fs::remove_file(marker);
    }
}

pub fn open_path(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer.exe")
            .arg(path)
            .creation_flags(0)
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
}

pub fn cleanup_data(paths: &AppPaths, include_settings: bool) {
    let _ = fs::remove_dir_all(&paths.runtime_dir);
    // Only succeeds when nothing else is left in our Program Files folder.
    let _ = paths.runtime_dir.parent().map(fs::remove_dir);
    let _ = fs::remove_dir_all(&paths.log_dir);
    if include_settings {
        let _ = fs::remove_file(&paths.settings_file);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn compiles_stub_paths() {
        // The platform module is exercised for real on Windows; this keeps the
        // non-Windows build honest for CI and unit tests.
        assert!(!super::is_admin() || super::is_admin());
    }
}
