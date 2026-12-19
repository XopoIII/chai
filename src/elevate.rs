//! Windows elevation: run the command again with administrator rights.
//!
//! Unix builds hand the work to `sudo`. Windows has no equivalent that keeps the
//! terminal attached, so the command is started again through the UAC `runas`
//! verb in a hidden console. Its output is captured to a temporary file and
//! replayed here, and its exit code becomes ours.

#![expect(
    unsafe_code,
    reason = "ShellExecuteExW and the process wait have no safe wrapper without extra crates"
)]

use std::ffi::OsStr;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::ui::Style;

/// Keep the process handle so the caller can wait for the elevated copy.
const SEE_MASK_NOCLOSEPROCESS: u32 = 0x0000_0040;
const SW_HIDE: i32 = 0;
const WAIT_TIMEOUT: u32 = 0x102;
/// `ERROR_CANCELLED`: the user declined the UAC prompt.
const ERROR_CANCELLED: i32 = 1223;
/// `TOKEN_QUERY` and `TokenElevation`: ask the token whether it is elevated.
const TOKEN_QUERY: u32 = 0x0008;
const TOKEN_ELEVATION: i32 = 20;

/// Win32 `SHELLEXECUTEINFOW`, used only to ask the shell for an elevated copy.
#[repr(C)]
struct ShellExecuteInfo {
    size: u32,
    mask: u32,
    window: *mut core::ffi::c_void,
    verb: *const u16,
    file: *const u16,
    parameters: *const u16,
    directory: *const u16,
    show: i32,
    instance: *mut core::ffi::c_void,
    id_list: *mut core::ffi::c_void,
    class: *const u16,
    class_key: *mut core::ffi::c_void,
    hot_key: u32,
    icon: *mut core::ffi::c_void,
    process: *mut core::ffi::c_void,
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteExW(info: *mut ShellExecuteInfo) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut core::ffi::c_void;
    fn GetTokenInformation(
        token: *mut core::ffi::c_void,
        class: i32,
        info: *mut core::ffi::c_void,
        length: u32,
        needed: *mut u32,
    ) -> i32;
    fn WaitForSingleObject(handle: *mut core::ffi::c_void, milliseconds: u32) -> u32;
    fn GetExitCodeProcess(handle: *mut core::ffi::c_void, code: *mut u32) -> i32;
    fn CloseHandle(handle: *mut core::ffi::c_void) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(
        process: *mut core::ffi::c_void,
        access: u32,
        token: *mut *mut core::ffi::c_void,
    ) -> i32;
}

/// Win32 `TOKEN_ELEVATION`.
#[repr(C)]
struct TokenElevation {
    elevated: u32,
}

/// Returns true when the current token already has administrator rights.
///
/// Unlike `net session`, this does not depend on the Server service, so a
/// machine with that service disabled cannot fall into a UAC loop.
pub(crate) fn is_elevated() -> bool {
    unsafe {
        let mut token: *mut core::ffi::c_void = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) == 0 {
            return false;
        }
        let mut elevation = TokenElevation { elevated: 0 };
        let mut size = 0u32;
        let read = GetTokenInformation(
            token,
            TOKEN_ELEVATION,
            (&raw mut elevation).cast(),
            u32::try_from(size_of::<TokenElevation>()).unwrap_or(u32::MAX),
            &raw mut size,
        );
        CloseHandle(token);
        read != 0 && elevation.elevated != 0
    }
}

/// Runs the current executable with `args` as administrator and waits for it.
///
/// The child writes to a temporary log instead of the caller's terminal,
/// because an elevated console is a new window; the log is replayed afterwards.
pub(crate) fn relaunch(style: &Style, args: &[impl AsRef<str>]) -> ExitCode {
    // The elevated copy inherits `CHAI_ELEVATED`; seeing it again means the
    // token was not actually elevated, and another UAC prompt would loop.
    if std::env::var_os("CHAI_ELEVATED").is_some() {
        style.err("admin", "elevation did not take effect");
        return ExitCode::from(1);
    }
    let Ok(executable) = std::env::current_exe() else {
        style.err("admin", "cannot resolve the current executable");
        return ExitCode::from(1);
    };
    let workdir = executable
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let scratch = scratch_dir();
    let log = scratch.join("out.log");
    let script = scratch.join("run.cmd");
    let body = script_body(&executable, args, &log);
    if let Err(error) = std::fs::write(&script, body) {
        let _ = std::fs::remove_dir_all(&scratch);
        style.err(
            "admin",
            &format!("cannot write the elevation script: {error}"),
        );
        return ExitCode::from(1);
    }

    style.info("admin", "requesting administrator rights");
    let shell = std::env::var_os("COMSPEC").unwrap_or_else(|| "cmd.exe".into());
    let verb = wide("runas");
    let file = wide(&shell);
    let parameters = wide(format!("/d /s /c \"\"{}\"\"", script.display()));
    let directory = wide(workdir.as_os_str());
    let mut info = ShellExecuteInfo {
        size: u32::try_from(size_of::<ShellExecuteInfo>()).unwrap_or(u32::MAX),
        mask: SEE_MASK_NOCLOSEPROCESS,
        window: std::ptr::null_mut(),
        verb: verb.as_ptr(),
        file: file.as_ptr(),
        parameters: parameters.as_ptr(),
        directory: directory.as_ptr(),
        show: SW_HIDE,
        instance: std::ptr::null_mut(),
        id_list: std::ptr::null_mut(),
        class: std::ptr::null(),
        class_key: std::ptr::null_mut(),
        hot_key: 0,
        icon: std::ptr::null_mut(),
        process: std::ptr::null_mut(),
    };

    let started = unsafe { ShellExecuteExW(&raw mut info) };
    if started == 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_CANCELLED) {
            style.warn("admin", "elevation was cancelled");
        } else {
            style.err("admin", &error.to_string());
        }
        cleanup(&scratch);
        return ExitCode::from(1);
    }
    if info.process.is_null() {
        style.err("admin", "the elevated copy did not start");
        cleanup(&scratch);
        return ExitCode::from(1);
    }

    let process = info.process;
    style.info("admin", "waiting for the elevated copy to finish");
    let mut printed = 0u64;
    unsafe {
        loop {
            let result = WaitForSingleObject(process, 200);
            printed = replay_from(&log, printed);
            if result != WAIT_TIMEOUT {
                break;
            }
        }
    }
    printed = replay_from(&log, printed);
    let _ = printed;
    let code = unsafe {
        let mut code: u32 = 1;
        let read = GetExitCodeProcess(process, &raw mut code);
        CloseHandle(process);
        if read == 0 {
            1
        } else {
            u8::try_from(code & 0xFF).unwrap_or(1)
        }
    };
    cleanup(&scratch);
    ExitCode::from(code)
}

/// A fresh per-run directory for the elevation script and its output log.
fn scratch_dir() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos() as u64);
    let seed = nanos ^ (u64::from(std::process::id()) << 32);
    for attempt in 0..16_u64 {
        let suffix = seed.wrapping_add(attempt.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let path = std::env::temp_dir().join(format!("chai-elevate-{suffix:016x}"));
        match std::fs::DirBuilder::new().create(&path) {
            Ok(()) => return path,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => {
                return std::env::temp_dir().join(format!("chai-elevate-{}", std::process::id()));
            }
        }
    }
    std::env::temp_dir().join(format!("chai-elevate-{}", std::process::id()))
}

/// The batch file the elevated copy runs: it captures output and keeps the code.
fn script_body(executable: &Path, args: &[impl AsRef<str>], log: &Path) -> String {
    format!(
        "@echo off\r\nset \"CHAI_ELEVATED=1\"\r\n\"{}\" {} > \"{}\" 2>&1\r\nexit /b %ERRORLEVEL%\r\n",
        batch(&executable.display().to_string()),
        batch(&command_line(args)),
        batch(&log.display().to_string())
    )
}

/// Quotes an argument for the batch file that forwards it to `chai.exe`.
fn command_line(args: &[impl AsRef<str>]) -> String {
    args.iter()
        .map(|arg| {
            let arg = arg.as_ref();
            if arg.is_empty() || arg.contains([' ', '\t', '"']) {
                format!("\"{}\"", arg.replace('"', "\"\""))
            } else {
                arg.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Escapes percent signs, which a batch file would otherwise expand.
fn batch(text: &str) -> String {
    text.replace('%', "%%")
}

fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value
        .as_ref()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Shows what the elevated copy printed, which the caller never saw.
fn replay_from(log: &Path, printed: u64) -> u64 {
    let Ok(bytes) = std::fs::read(log) else {
        return printed;
    };
    let start = usize::try_from(printed).unwrap_or(usize::MAX);
    if bytes.len() <= start {
        return printed;
    }
    print!("{}", String::from_utf8_lossy(&bytes[start..]));
    let _ = std::io::stdout().flush();
    bytes.len() as u64
}

fn cleanup(scratch: &Path) {
    let _ = std::fs::remove_dir_all(scratch);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_execute_info_has_the_win32_layout() {
        let expected = if cfg!(target_pointer_width = "64") {
            112
        } else {
            60
        };
        assert_eq!(size_of::<ShellExecuteInfo>(), expected);
    }

    #[test]
    fn forwards_arguments_and_the_exit_code() {
        use std::os::windows::process::CommandExt;

        let directory = std::env::temp_dir().join(format!("chai elevate {}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let script = directory.join("run.cmd");
        let log = directory.join("out.log");
        let shell = std::env::var_os("COMSPEC").unwrap_or_else(|| "cmd.exe".into());
        let run = |args: &[&str]| {
            let body = script_body(Path::new(&shell), args, &log);
            std::fs::write(&script, body).unwrap();
            std::process::Command::new(&shell)
                .raw_arg(format!("/d /s /c \"\"{}\"\"", script.display()))
                .status()
                .unwrap()
        };

        assert!(run(&["/d", "/c", "echo", "hello world"]).success());
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("hello world"));

        assert_eq!(run(&["/d", "/c", "exit", "7"]).code(), Some(7));
        let _ = std::fs::remove_dir_all(&directory);
    }
}
