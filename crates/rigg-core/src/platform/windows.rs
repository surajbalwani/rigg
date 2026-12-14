//! Windows implementations.
//!
//! Junctions are implemented with `DeviceIoControl` (`FSCTL_SET_REPARSE_POINT`
//! / `FSCTL_GET_REPARSE_POINT`), which needs no admin rights. The few Win32
//! functions required are declared by hand to avoid a new dependency.

use crate::{Error, Result};
use std::ffi::OsStr;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

type Hkey = isize;
const HKEY_CURRENT_USER: Hkey = 0x8000_0001u32 as i32 as isize;
const HKEY_LOCAL_MACHINE: Hkey = 0x8000_0002u32 as i32 as isize;
const KEY_QUERY_VALUE: u32 = 0x1;
const KEY_SET_VALUE: u32 = 0x2;
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const ERROR_SUCCESS: i32 = 0;
const ERROR_FILE_NOT_FOUND: i32 = 2;
const ERROR_MORE_DATA: i32 = 234;
const HWND_BROADCAST: isize = 0xFFFF;
const WM_SETTINGCHANGE: u32 = 0x001A;
const SMTO_ABORTIFHUNG: u32 = 0x0002;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegOpenKeyExW(
        key: Hkey,
        sub_key: *const u16,
        options: u32,
        sam: u32,
        result: *mut Hkey,
    ) -> i32;
    fn RegCreateKeyExW(
        key: Hkey,
        sub_key: *const u16,
        reserved: u32,
        class: *const u16,
        options: u32,
        sam: u32,
        security: *const core::ffi::c_void,
        result: *mut Hkey,
        disposition: *mut u32,
    ) -> i32;
    fn RegQueryValueExW(
        key: Hkey,
        name: *const u16,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        len: *mut u32,
    ) -> i32;
    fn RegSetValueExW(
        key: Hkey,
        name: *const u16,
        reserved: u32,
        kind: u32,
        data: *const u8,
        len: u32,
    ) -> i32;
    fn RegCloseKey(key: Hkey) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ExpandEnvironmentStringsW(src: *const u16, dst: *mut u16, size: u32) -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SendMessageTimeoutW(
        hwnd: isize,
        msg: u32,
        wparam: usize,
        lparam: isize,
        flags: u32,
        timeout_ms: u32,
        result: *mut usize,
    ) -> isize;
}

// ---------------------------------------------------------------- job object

const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;

#[repr(C)]
#[derive(Default)]
struct JobBasicLimit {
    per_process_user_time: i64,
    per_job_user_time: i64,
    limit_flags: u32,
    min_working_set: usize,
    max_working_set: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[repr(C)]
#[derive(Default)]
struct JobExtendedLimit {
    basic: JobBasicLimit,
    io: [u64; 6],
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(attrs: *const core::ffi::c_void, name: *const u16) -> isize;
    fn SetInformationJobObject(
        job: isize,
        class: i32,
        info: *const core::ffi::c_void,
        len: u32,
    ) -> i32;
    fn AssignProcessToJobObject(job: isize, process: *mut core::ffi::c_void) -> i32;
}

/// A job object that kills every process assigned to it (children and their descendants) when
/// it is dropped.
pub struct KillOnCloseJob(isize);

impl KillOnCloseJob {
    pub fn new() -> Option<KillOnCloseJob> {
        // SAFETY: null attributes and name are allowed.
        let job = unsafe { CreateJobObjectW(core::ptr::null(), core::ptr::null()) };
        if job == 0 {
            return None;
        }
        let mut info = JobExtendedLimit::default();
        info.basic.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `info` is a valid JOBOBJECT_EXTENDED_LIMIT_INFORMATION.
        let ok = unsafe {
            SetInformationJobObject(
                job,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                (&raw const info).cast(),
                size_of::<JobExtendedLimit>() as u32,
            )
        };
        if ok == 0 {
            // SAFETY: `job` was created above and is closed once.
            unsafe { CloseHandle(job as Handle) };
            return None;
        }
        Some(KillOnCloseJob(job))
    }

    /// Put a process into the job. A failure (a parent job that cannot be nested) is ignored:
    /// the caller still kills the process itself.
    pub fn assign(&self, child: &std::process::Child) {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: both handles are valid for the duration of the call.
        unsafe {
            AssignProcessToJobObject(self.0, child.as_raw_handle());
        }
    }
}

impl Drop for KillOnCloseJob {
    fn drop(&mut self) {
        // SAFETY: the handle is closed exactly once; closing it kills the job's processes.
        unsafe {
            CloseHandle(self.0 as Handle);
        }
    }
}

fn wstr(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn reg_err(what: &str, code: i32) -> Error {
    reg_err_in("HKCU", what, code)
}

fn reg_err_in(hive: &str, what: &str, code: i32) -> Error {
    Error::Io {
        path: PathBuf::from(format!(r"{hive}\{what}")),
        source: std::io::Error::from_raw_os_error(code),
    }
}

/// Open registry key closed on drop.
struct RegKey(Hkey);

impl Drop for RegKey {
    fn drop(&mut self) {
        // SAFETY: the key was opened by RegOpenKeyExW/RegCreateKeyExW and is closed once.
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

/// Read `Path` under `HKCU\<subkey>` as text plus its registry type. `None` when the key or
/// value does not exist.
fn read_path_in(subkey: &str) -> Result<Option<(String, u32)>> {
    read_path_at(HKEY_CURRENT_USER, "HKCU", subkey)
}

/// [`read_path_in`] for any hive (`hive_name` is only used in error messages). Read-only.
fn read_path_at(hive: Hkey, hive_name: &str, subkey: &str) -> Result<Option<(String, u32)>> {
    let reg_err = |what: &str, code: i32| reg_err_in(hive_name, what, code);
    let sub = wstr(subkey);
    let mut key: Hkey = 0;
    // SAFETY: `sub` is NUL-terminated; `key` is a valid out pointer.
    let rc = unsafe { RegOpenKeyExW(hive, sub.as_ptr(), 0, KEY_QUERY_VALUE, &mut key) };
    if rc == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if rc != ERROR_SUCCESS {
        return Err(reg_err(subkey, rc));
    }
    let key = RegKey(key);
    let name = wstr("Path");

    let mut kind = 0u32;
    let mut len = 0u32;
    // SAFETY: size query only (null data pointer).
    let rc = unsafe {
        RegQueryValueExW(
            key.0,
            name.as_ptr(),
            core::ptr::null_mut(),
            &mut kind,
            core::ptr::null_mut(),
            &mut len,
        )
    };
    if rc == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if rc != ERROR_SUCCESS {
        return Err(reg_err(&format!(r"{subkey}\Path"), rc));
    }
    // The value can grow between the two calls: retry with the size the API reports.
    let mut buf = vec![0u8; len as usize + 2];
    loop {
        let mut cap = buf.len() as u32;
        // SAFETY: `buf` is valid for `cap` bytes.
        let rc = unsafe {
            RegQueryValueExW(
                key.0,
                name.as_ptr(),
                core::ptr::null_mut(),
                &mut kind,
                buf.as_mut_ptr(),
                &mut cap,
            )
        };
        if rc == ERROR_MORE_DATA {
            buf = vec![0u8; cap as usize + 2];
            continue;
        }
        if rc != ERROR_SUCCESS {
            return Err(reg_err(&format!(r"{subkey}\Path"), rc));
        }
        buf.truncate(cap as usize);
        break;
    }
    if kind != REG_SZ && kind != REG_EXPAND_SZ {
        return Err(Error::Detect(format!(
            r"{hive_name}\{subkey}\Path has an unexpected registry type ({kind})"
        )));
    }
    let units: Vec<u16> = buf
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    Ok(Some((String::from_utf16_lossy(&units[..end]), kind)))
}

/// Write `Path` under `HKCU\<subkey>` (creating the key if needed) with registry type `kind`.
fn write_path_in(subkey: &str, value: &str, kind: u32) -> Result<()> {
    let sub = wstr(subkey);
    let mut key: Hkey = 0;
    // SAFETY: `sub` is NUL-terminated; out pointers are valid.
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            0,
            core::ptr::null(),
            0,
            KEY_SET_VALUE,
            core::ptr::null(),
            &mut key,
            core::ptr::null_mut(),
        )
    };
    if rc != ERROR_SUCCESS {
        return Err(reg_err(subkey, rc));
    }
    let key = RegKey(key);
    let name = wstr("Path");
    let data: Vec<u8> = wstr(value).iter().flat_map(|u| u.to_le_bytes()).collect();
    // SAFETY: `data` holds the NUL-terminated UTF-16 value, length in bytes.
    let rc = unsafe {
        RegSetValueExW(
            key.0,
            name.as_ptr(),
            0,
            kind,
            data.as_ptr(),
            data.len() as u32,
        )
    };
    if rc != ERROR_SUCCESS {
        return Err(reg_err(&format!(r"{subkey}\Path"), rc));
    }
    Ok(())
}

fn add_dir_in(subkey: &str, dir: &Path) -> Result<bool> {
    let dir = dir.to_string_lossy();
    let (current, kind) = read_path_in(subkey)?.unwrap_or((String::new(), REG_EXPAND_SZ));
    let updated = crate::platform::prepend_path_entry(&current, &dir);
    if updated == current {
        return Ok(false);
    }
    write_path_in(subkey, &updated, kind)?;
    Ok(true)
}

/// The per-user `PATH` (`HKCU\Environment\Path`) exactly as stored (unexpanded), or `None`
/// when there is no such value. Read-only.
pub fn read_user_path() -> Result<Option<String>> {
    Ok(read_path_in("Environment")?.map(|(v, _)| v))
}

/// Replace the per-user `PATH` (`HKCU\Environment\Path`) with `value`, keeping the stored
/// registry type (`REG_EXPAND_SZ` for a new value). Call [`broadcast_env_change`] afterwards.
pub fn write_user_path(value: &str) -> Result<()> {
    let kind = read_path_in("Environment")?
        .map(|(_, k)| k)
        .unwrap_or(REG_EXPAND_SZ);
    write_path_in("Environment", value, kind)
}

const MACHINE_ENV_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";

/// The machine `PATH` (`HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment`)
/// with `%VARS%` expanded, or `None` when there is no such value. Read-only.
pub fn read_machine_path() -> Result<Option<String>> {
    let Some((value, kind)) = read_path_at(HKEY_LOCAL_MACHINE, "HKLM", MACHINE_ENV_KEY)? else {
        return Ok(None);
    };
    Ok(Some(if kind == REG_EXPAND_SZ {
        expand_env(&value)
    } else {
        value
    }))
}

/// Expand `%NAME%` references with `ExpandEnvironmentStringsW`; the input is returned
/// unchanged when the call fails.
pub fn expand_env(value: &str) -> String {
    let src = wstr(value);
    // SAFETY: size query with a null buffer; `src` is NUL-terminated.
    let need = unsafe { ExpandEnvironmentStringsW(src.as_ptr(), core::ptr::null_mut(), 0) };
    if need == 0 {
        return value.to_string();
    }
    let mut buf = vec![0u16; need as usize];
    // SAFETY: `buf` is valid for `need` UTF-16 units.
    let n = unsafe { ExpandEnvironmentStringsW(src.as_ptr(), buf.as_mut_ptr(), need) };
    if n == 0 || n > need {
        return value.to_string();
    }
    let end = buf.iter().position(|&u| u == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Put `dir` at the front of the per-user `PATH` (`HKCU\Environment\Path`), without admin
/// rights. Keeps the value's registry type (`REG_EXPAND_SZ` for a new value), removes other
/// occurrences of `dir` (case-insensitive) and leaves everything else as it was.
///
/// Returns `true` when the value changed, `false` when `dir` was already first. Call
/// [`broadcast_env_change`] afterwards so running programs notice.
pub fn add_dir_to_user_path(dir: &Path) -> Result<bool> {
    add_dir_in("Environment", dir)
}

/// Broadcast WM_SETTINGCHANGE("Environment") so running shells pick up PATH changes.
/// Waits at most 5 seconds per hung window.
pub fn broadcast_env_change() -> Result<()> {
    let param = wstr("Environment");
    let mut result = 0usize;
    // SAFETY: `param` is a NUL-terminated wide string that outlives the call.
    let rc = unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            param.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            5000,
            &mut result,
        )
    };
    if rc == 0 {
        // 0 is also what a timeout looks like; GetLastError is 0 then. Not worth failing for.
        let e = std::io::Error::last_os_error();
        if e.raw_os_error().unwrap_or(0) != 0 {
            return Err(Error::Io {
                path: PathBuf::from("WM_SETTINGCHANGE"),
                source: e,
            });
        }
    }
    Ok(())
}

type Handle = *mut core::ffi::c_void;
const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_SHARE_ALL: u32 = 0x7; // read | write | delete
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
const FSCTL_GET_REPARSE_POINT: u32 = 0x0009_00A8;
const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
const MAX_REPARSE_BUFFER: usize = 16 * 1024;
/// Header: tag(4) + data length(2) + reserved(2).
const REPARSE_HEADER: usize = 8;
/// Mount point fields before the path buffer: 4 x u16.
const MOUNT_FIELDS: usize = 8;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const core::ffi::c_void,
        disposition: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    fn DeviceIoControl(
        device: Handle,
        code: u32,
        in_buf: *const core::ffi::c_void,
        in_len: u32,
        out_buf: *mut core::ffi::c_void,
        out_len: u32,
        returned: *mut u32,
        overlapped: *mut core::ffi::c_void,
    ) -> i32;
    fn CloseHandle(h: Handle) -> i32;
}

fn io_err(path: &Path, source: std::io::Error) -> Error {
    Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// Owned handle closed on drop.
struct OwnedHandle(Handle);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by CreateFileW and is closed once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn open_reparse(path: &Path, access: u32) -> std::io::Result<OwnedHandle> {
    let w = wide(path);
    // SAFETY: `w` is NUL-terminated and outlives the call.
    let h = unsafe {
        CreateFileW(
            w.as_ptr(),
            access,
            FILE_SHARE_ALL,
            core::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            core::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(OwnedHandle(h))
    }
}

/// Absolute path without the `\\?\` prefix, suitable for a junction target.
fn clean_absolute(p: &Path) -> std::io::Result<PathBuf> {
    let abs = std::path::absolute(p)?;
    let s = abs.as_os_str().to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return Ok(PathBuf::from(format!(r"\\{rest}")));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        return Ok(PathBuf::from(rest.to_string()));
    }
    Ok(abs)
}

fn set_reparse(link: &Path, target: &Path) -> std::io::Result<()> {
    let target = clean_absolute(target)?;
    let substitute: Vec<u16> = OsStr::new(r"\??\")
        .encode_wide()
        .chain(target.as_os_str().encode_wide())
        .collect();
    let print: Vec<u16> = target.as_os_str().encode_wide().collect();

    // PathBuffer: substitute + NUL + print + NUL.
    let sub_bytes = substitute.len() * 2;
    let print_bytes = print.len() * 2;
    let path_buffer_len = sub_bytes + 2 + print_bytes + 2;
    let data_len = MOUNT_FIELDS + path_buffer_len;
    if REPARSE_HEADER + data_len > MAX_REPARSE_BUFFER {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "junction target path is too long",
        ));
    }

    let mut buf: Vec<u8> = Vec::with_capacity(REPARSE_HEADER + data_len);
    buf.extend_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
    buf.extend_from_slice(&(data_len as u16).to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes()); // substitute offset
    buf.extend_from_slice(&(sub_bytes as u16).to_le_bytes());
    buf.extend_from_slice(&((sub_bytes + 2) as u16).to_le_bytes()); // print offset
    buf.extend_from_slice(&(print_bytes as u16).to_le_bytes());
    for u in substitute
        .iter()
        .chain(Some(&0))
        .chain(print.iter())
        .chain(Some(&0))
    {
        buf.extend_from_slice(&u.to_le_bytes());
    }

    let h = open_reparse(link, GENERIC_WRITE)?;
    let mut returned = 0u32;
    // SAFETY: `buf` is a valid reparse buffer of the stated length.
    let ok = unsafe {
        DeviceIoControl(
            h.0,
            FSCTL_SET_REPARSE_POINT,
            buf.as_ptr().cast(),
            buf.len() as u32,
            core::ptr::null_mut(),
            0,
            &mut returned,
            core::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// A temp name next to `link` (same directory, so a rename stays on one volume).
fn sibling_name(link: &Path, tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut name = link.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".rigg-{tag}-{}-{n}", std::process::id()));
    link.with_file_name(name)
}

/// Create a directory junction at `link` pointing to `target` (no admin needed).
///
/// `link` must not exist, or must itself be a junction, in which case it is
/// re-pointed. A real directory or file at `link` is an error.
///
/// Atomic: the new junction is built under a temp name next to `link`, then swapped in
/// (old link renamed away, new one renamed into place, old one removed). A failure at any
/// step leaves the old junction untouched and no temp entry behind.
pub fn create_junction(link: &Path, target: &Path) -> Result<()> {
    let existing = std::fs::symlink_metadata(link).is_ok();
    if existing {
        // Only replace an existing junction; never touch a real directory.
        read_junction_target(link)?;
    }
    let new = sibling_name(link, "new");
    std::fs::create_dir(&new).map_err(|e| io_err(link, e))?;
    if let Err(e) = set_reparse(&new, target) {
        let _ = std::fs::remove_dir(&new);
        return Err(io_err(link, e));
    }
    if !existing {
        if let Err(e) = std::fs::rename(&new, link) {
            let _ = remove_junction(&new);
            return Err(io_err(link, e));
        }
        return Ok(());
    }
    let old = sibling_name(link, "old");
    if let Err(e) = std::fs::rename(link, &old) {
        let _ = remove_junction(&new);
        return Err(io_err(link, e));
    }
    if let Err(e) = std::fs::rename(&new, link) {
        // Put the old junction back.
        let _ = std::fs::rename(&old, link);
        let _ = remove_junction(&new);
        return Err(io_err(link, e));
    }
    // The swap is done; failing to delete the old (now unreferenced) link is not an error.
    let _ = remove_junction(&old);
    Ok(())
}

/// Read the target of the junction at `link`. Errors if `link` is not a junction.
pub fn read_junction_target(link: &Path) -> Result<PathBuf> {
    let h = open_reparse(link, GENERIC_READ).map_err(|e| io_err(link, e))?;
    let mut buf = vec![0u8; MAX_REPARSE_BUFFER];
    let mut returned = 0u32;
    // SAFETY: `buf` is valid for MAX_REPARSE_BUFFER bytes.
    let ok = unsafe {
        DeviceIoControl(
            h.0,
            FSCTL_GET_REPARSE_POINT,
            core::ptr::null(),
            0,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &mut returned,
            core::ptr::null_mut(),
        )
    };
    if ok == 0 {
        // ERROR_NOT_A_REPARSE_POINT (4390) for a plain directory.
        return Err(io_err(link, std::io::Error::last_os_error()));
    }
    let returned = returned as usize;
    let not_junction = || {
        io_err(
            link,
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a directory junction"),
        )
    };
    if returned < REPARSE_HEADER + MOUNT_FIELDS {
        return Err(not_junction());
    }
    let tag = u32::from_le_bytes(buf[0..4].try_into().unwrap());
    if tag != IO_REPARSE_TAG_MOUNT_POINT {
        return Err(not_junction());
    }
    let u16_at = |o: usize| u16::from_le_bytes([buf[o], buf[o + 1]]) as usize;
    let sub_off = u16_at(8);
    let sub_len = u16_at(10);
    let start = REPARSE_HEADER + MOUNT_FIELDS + sub_off;
    if start + sub_len > returned || sub_len % 2 != 0 {
        return Err(not_junction());
    }
    let units: Vec<u16> = buf[start..start + sub_len]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    let s = std::ffi::OsString::from_wide(&units);
    let s = s.to_string_lossy();
    let s = s.strip_prefix(r"\??\").unwrap_or(&s);
    Ok(PathBuf::from(s.to_string()))
}

/// Remove the junction at `link` without touching its target. Refuses to
/// remove anything that is not a junction.
pub fn remove_junction(link: &Path) -> Result<()> {
    read_junction_target(link)?;
    // RemoveDirectoryW on a reparse point removes the point, not the target.
    std::fs::remove_dir(link).map_err(|e| io_err(link, e))
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetDiskFreeSpaceExW(
        dir: *const u16,
        free_to_caller: *mut u64,
        total: *mut u64,
        total_free: *mut u64,
    ) -> i32;
}

/// Free bytes available to the current user on the volume holding `dir` (`None` when unknown).
pub fn free_space(dir: &Path) -> Option<u64> {
    let w = wide(dir);
    let (mut caller, mut total, mut free) = (0u64, 0u64, 0u64);
    // SAFETY: `w` is NUL-terminated and outlives the call; the out pointers are valid.
    let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut caller, &mut total, &mut free) };
    (ok != 0).then_some(caller)
}

/// Whether the entry is a reparse point (junction, symlink, mount point, cloud placeholder).
pub fn is_reparse_point(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegDeleteKeyW(key: Hkey, sub_key: *const u16) -> i32;
    }

    #[test]
    fn expand_env_expands_known_variables_and_keeps_unknown_ones() {
        let root = std::env::var("SystemRoot").unwrap();
        assert_eq!(
            expand_env(r"%SystemRoot%\System32"),
            format!(r"{root}\System32")
        );
        assert_eq!(expand_env("plain"), "plain");
        assert_eq!(expand_env(""), "");
        assert_eq!(
            expand_env("%RIGG_SURELY_UNSET_VAR%"),
            "%RIGG_SURELY_UNSET_VAR%"
        );
    }

    /// Read-only: the real machine PATH is readable, expanded and contains System32.
    #[test]
    fn machine_path_is_readable_and_expanded() {
        let p = read_machine_path().unwrap().expect("machine PATH exists");
        assert!(!p.contains("%SystemRoot%"), "{p}");
        assert!(p.to_lowercase().contains("system32"), "{p}");
    }

    /// Exercises the registry read/write against a scratch key (never `HKCU\Environment`).
    #[test]
    fn registry_path_roundtrip_in_scratch_key() {
        let sub = format!(r"Software\rigg-test-{}", std::process::id());
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let w = wstr(&self.0);
                // SAFETY: NUL-terminated key name.
                unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, w.as_ptr()) };
            }
        }
        let _cleanup = Cleanup(sub.clone());
        assert_ne!(sub, "Environment");

        assert_eq!(read_path_in(&sub).unwrap(), None);
        // New value: created as REG_EXPAND_SZ.
        assert!(add_dir_in(&sub, Path::new(r"C:\rigg\shims")).unwrap());
        assert_eq!(
            read_path_in(&sub).unwrap(),
            Some((r"C:\rigg\shims".to_string(), REG_EXPAND_SZ))
        );
        // Second run: nothing changes.
        assert!(!add_dir_in(&sub, Path::new(r"c:\RIGG\shims\")).unwrap());

        // An existing REG_SZ value keeps its type and %VARS% stay unexpanded.
        write_path_in(&sub, r"%USERPROFILE%\bin;C:\rigg\shims;C:\x", REG_SZ).unwrap();
        assert!(add_dir_in(&sub, Path::new(r"C:\rigg\shims")).unwrap());
        assert_eq!(
            read_path_in(&sub).unwrap(),
            Some((r"C:\rigg\shims;%USERPROFILE%\bin;C:\x".to_string(), REG_SZ))
        );
    }

    #[test]
    fn junction_create_read_repoint_remove() {
        let t = tempfile::TempDir::new().unwrap();
        let a = t.path().join("a");
        let b = t.path().join("b");
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        fs::write(a.join("who.txt"), "a").unwrap();
        fs::write(b.join("who.txt"), "b").unwrap();
        let link = t.path().join("link");

        create_junction(&link, &a).unwrap();
        assert_eq!(fs::read_to_string(link.join("who.txt")).unwrap(), "a");
        let got = read_junction_target(&link).unwrap();
        assert_eq!(clean_absolute(&got).unwrap(), clean_absolute(&a).unwrap());

        create_junction(&link, &b).unwrap();
        assert_eq!(fs::read_to_string(link.join("who.txt")).unwrap(), "b");
        let got = read_junction_target(&link).unwrap();
        assert_eq!(clean_absolute(&got).unwrap(), clean_absolute(&b).unwrap());

        remove_junction(&link).unwrap();
        assert!(fs::symlink_metadata(&link).is_err());
        // Targets are untouched.
        assert_eq!(fs::read_to_string(a.join("who.txt")).unwrap(), "a");
        assert_eq!(fs::read_to_string(b.join("who.txt")).unwrap(), "b");
    }

    #[test]
    fn refuses_to_touch_real_directories() {
        let t = tempfile::TempDir::new().unwrap();
        let real = t.path().join("real");
        fs::create_dir(&real).unwrap();
        fs::write(real.join("keep.txt"), "x").unwrap();
        assert!(read_junction_target(&real).is_err());
        assert!(remove_junction(&real).is_err());
        assert!(create_junction(&real, t.path()).is_err());
        assert!(real.join("keep.txt").exists());
    }

    // ----------------------------------------------------------------------------------
    // Backfilled tests
    // ----------------------------------------------------------------------------------

    /// A scratch registry key under `HKCU\Software` that is deleted when dropped. Never
    /// `HKCU\Environment`.
    struct Scratch(String);

    impl Scratch {
        fn new(label: &str) -> Scratch {
            let sub = format!(r"Software\rigg-test-{}-{label}", std::process::id());
            assert_ne!(sub, "Environment");
            // Start clean in case an earlier crashed run left the key behind.
            let w = wstr(&sub);
            // SAFETY: NUL-terminated key name.
            unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, w.as_ptr()) };
            Scratch(sub)
        }

        fn key(&self) -> &str {
            &self.0
        }

        /// Create the key without any value.
        fn create_empty(&self) {
            let sub = wstr(&self.0);
            let mut key: Hkey = 0;
            // SAFETY: valid NUL-terminated name and out pointers.
            let rc = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    sub.as_ptr(),
                    0,
                    core::ptr::null(),
                    0,
                    KEY_SET_VALUE,
                    core::ptr::null(),
                    &mut key,
                    core::ptr::null_mut(),
                )
            };
            assert_eq!(rc, ERROR_SUCCESS);
            drop(RegKey(key));
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let w = wstr(&self.0);
            // SAFETY: NUL-terminated key name.
            unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, w.as_ptr()) };
        }
    }

    #[test]
    fn registry_missing_key_and_missing_value_both_read_as_none() {
        let s = Scratch::new("missing");
        assert_eq!(read_path_in(s.key()).unwrap(), None, "no key");
        s.create_empty();
        assert_eq!(
            read_path_in(s.key()).unwrap(),
            None,
            "key without a Path value"
        );
    }

    #[test]
    fn registry_value_of_the_wrong_type_is_a_detect_error() {
        let s = Scratch::new("badtype");
        const REG_BINARY: u32 = 3;
        write_path_in(s.key(), "ab", REG_BINARY).unwrap();
        match read_path_in(s.key()) {
            Err(Error::Detect(m)) => {
                assert!(m.contains("unexpected registry type (3)"), "{m}");
                assert!(m.contains(s.key()), "{m}");
            }
            other => panic!("expected Detect error, got {other:?}"),
        }
        // add_dir_in propagates the error and does not overwrite the value.
        assert!(add_dir_in(s.key(), Path::new(r"C:\x")).is_err());
    }

    #[test]
    fn registry_empty_value_gets_the_dir_and_keeps_its_type() {
        let s = Scratch::new("empty");
        write_path_in(s.key(), "", REG_SZ).unwrap();
        assert_eq!(
            read_path_in(s.key()).unwrap(),
            Some((String::new(), REG_SZ))
        );
        assert!(add_dir_in(s.key(), Path::new(r"C:\rigg\shims")).unwrap());
        assert_eq!(
            read_path_in(s.key()).unwrap(),
            Some((r"C:\rigg\shims".to_string(), REG_SZ))
        );
    }

    #[test]
    fn registry_unicode_and_long_values_round_trip() {
        let s = Scratch::new("unicode");
        let value = "C:\\Users\\Jos\u{e9}\\\u{65e5}\u{672c}\u{8a9e}\\bin;D:\\\u{1f600}\\x";
        write_path_in(s.key(), value, REG_EXPAND_SZ).unwrap();
        assert_eq!(
            read_path_in(s.key()).unwrap(),
            Some((value.to_string(), REG_EXPAND_SZ))
        );
        // ~10 KB value.
        let long: String = (0..800).map(|i| format!(r"C:\dir{i:04}\bin;")).collect();
        write_path_in(s.key(), &long, REG_SZ).unwrap();
        assert_eq!(read_path_in(s.key()).unwrap(), Some((long.clone(), REG_SZ)));
        assert!(add_dir_in(s.key(), Path::new(r"C:\rigg\shims")).unwrap());
        let (after, kind) = read_path_in(s.key()).unwrap().unwrap();
        assert_eq!(kind, REG_SZ);
        assert!(after.starts_with(r"C:\rigg\shims;C:\dir0000\bin;"));
        // The trailing `;` of the original became an empty entry that is dropped.
        assert!(after.ends_with(r"C:\dir0799\bin"));
    }

    #[test]
    fn registry_add_dir_is_idempotent_and_dedupes_variants() {
        let s = Scratch::new("idem");
        write_path_in(s.key(), r#"C:\a;"c:/RIGG/Shims/";C:\b"#, REG_EXPAND_SZ).unwrap();
        assert!(add_dir_in(s.key(), Path::new(r"C:\rigg\shims")).unwrap());
        let (v, _) = read_path_in(s.key()).unwrap().unwrap();
        assert_eq!(v, r"C:\rigg\shims;C:\a;C:\b");
        assert!(!add_dir_in(s.key(), Path::new(r"C:\rigg\shims")).unwrap());
        assert!(!add_dir_in(s.key(), Path::new(r"C:\RIGG\SHIMS\")).unwrap());
        assert_eq!(read_path_in(s.key()).unwrap().unwrap().0, v);
    }

    #[test]
    fn registry_unusable_key_names_are_errors_not_panics() {
        let long = format!(r"Software\rigg-test-{}", "k".repeat(400));
        assert!(write_path_in(&long, "x", REG_SZ).is_err());
        assert!(add_dir_in(&long, Path::new(r"C:\x")).is_err());
        // Reading may report "not found" or an error depending on the OS; it must not panic.
        let _ = read_path_in(&long);
    }

    #[test]
    fn registry_errors_name_the_key() {
        let e = reg_err(r"Software\x\Path", 5);
        match e {
            Error::Io { path, source } => {
                assert_eq!(path, PathBuf::from(r"HKCU\Software\x\Path"));
                assert_eq!(source.raw_os_error(), Some(5));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn reading_the_real_user_path_is_read_only_and_does_not_fail() {
        // Read-only: never writes HKCU\Environment.
        let v = read_user_path().unwrap();
        if let Some(p) = v {
            assert!(!p.contains('\0'));
        }
    }

    #[test]
    fn wstr_and_wide_are_nul_terminated_utf16() {
        assert_eq!(wstr(""), [0]);
        assert_eq!(wstr("a\u{65e5}"), [0x61, 0x65e5, 0]);
        assert_eq!(wstr("\u{1f600}"), [0xd83d, 0xde00, 0]);
        assert_eq!(wide(Path::new(r"C:\x")), [0x43, 0x3a, 0x5c, 0x78, 0]);
    }

    #[test]
    fn clean_absolute_strips_extended_prefixes_and_absolutizes() {
        let c = |s: &str| clean_absolute(Path::new(s)).unwrap();
        assert_eq!(c(r"\\?\C:\x\y"), PathBuf::from(r"C:\x\y"));
        assert_eq!(
            c(r"\\?\UNC\server\share\dir"),
            PathBuf::from(r"\\server\share\dir")
        );
        assert_eq!(c(r"C:\plain\path"), PathBuf::from(r"C:\plain\path"));
        assert_eq!(
            c("C:/forward/slashes"),
            PathBuf::from(r"C:\forward\slashes")
        );
        assert_eq!(
            c(r"C:\Mixed\CASE"),
            PathBuf::from(r"C:\Mixed\CASE"),
            "case is kept"
        );
        assert_eq!(
            c("C:\\Jos\u{e9}\\\u{65e5}"),
            PathBuf::from("C:\\Jos\u{e9}\\\u{65e5}")
        );
        assert_eq!(c(r"\\server\share\x"), PathBuf::from(r"\\server\share\x"));
        // Relative paths are made absolute against the current directory.
        let rel = c("some\\relative");
        assert!(rel.is_absolute(), "{rel:?}");
        assert!(rel.ends_with(r"some\relative"));
        assert_eq!(c(r"C:\a\.\b"), PathBuf::from(r"C:\a\b"));
    }

    #[test]
    fn set_reparse_on_a_missing_link_is_an_error() {
        let t = tempfile::TempDir::new().unwrap();
        let err = set_reparse(&t.path().join("missing"), t.path()).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn set_reparse_rejects_targets_that_do_not_fit_the_reparse_buffer() {
        let t = tempfile::TempDir::new().unwrap();
        let link = t.path().join("link");
        fs::create_dir(&link).unwrap();
        let target = PathBuf::from(format!(r"C:\{}", r"abcd\".repeat(2500)));
        let err = set_reparse(&link, &target).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
        assert!(err.to_string().contains("too long"));
    }

    #[test]
    fn reading_a_regular_file_or_a_missing_path_is_an_error() {
        let t = tempfile::TempDir::new().unwrap();
        let file = t.path().join("f.txt");
        fs::write(&file, "x").unwrap();
        assert!(read_junction_target(&file).is_err());
        assert!(remove_junction(&file).is_err());
        assert!(file.exists());
        match read_junction_target(&t.path().join("missing")) {
            Err(Error::Io { source, .. }) => {
                assert_eq!(source.kind(), std::io::ErrorKind::NotFound)
            }
            other => panic!("expected Io NotFound, got {other:?}"),
        }
        assert!(remove_junction(&t.path().join("missing")).is_err());
    }

    #[test]
    fn junction_error_messages_name_the_link() {
        let t = tempfile::TempDir::new().unwrap();
        let real = t.path().join("real dir");
        fs::create_dir(&real).unwrap();
        let msg = read_junction_target(&real).unwrap_err().to_string();
        assert!(msg.contains("real dir"), "{msg}");
    }

    /// Symlinks (needs Developer Mode or elevation; skipped when not permitted) are not
    /// junctions: all three operations must refuse and leave them alone.
    #[test]
    fn real_symlinks_are_not_treated_as_junctions() {
        let t = tempfile::TempDir::new().unwrap();
        let target = t.path().join("target");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("keep.txt"), "x").unwrap();
        let link = t.path().join("symlink");
        if std::os::windows::fs::symlink_dir(&target, &link).is_err() {
            eprintln!("skipped: creating symlinks is not permitted here");
            return;
        }
        assert!(read_junction_target(&link).is_err());
        assert!(remove_junction(&link).is_err());
        assert!(create_junction(&link, t.path()).is_err());
        assert!(fs::symlink_metadata(&link).is_ok(), "symlink untouched");
        assert!(target.join("keep.txt").exists());
        fs::remove_dir(&link).unwrap();
    }

    /// Store-app execution aliases are reparse points that are not mount points. Reading only.
    #[test]
    fn non_junction_reparse_points_are_refused() {
        let Some(local) = std::env::var_os("LOCALAPPDATA") else {
            return;
        };
        let apps = Path::new(&local).join("Microsoft").join("WindowsApps");
        let Ok(rd) = fs::read_dir(&apps) else {
            eprintln!("skipped: no WindowsApps folder");
            return;
        };
        let alias = rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|x| x == "exe") && p.is_file());
        let Some(alias) = alias else {
            eprintln!("skipped: no execution alias found");
            return;
        };
        assert!(read_junction_target(&alias).is_err());
    }

    #[test]
    fn create_junction_cleans_up_when_the_target_does_not_fit() {
        let t = tempfile::TempDir::new().unwrap();
        let link = t.path().join("link");
        let target = PathBuf::from(format!(r"C:\{}", r"abcd\".repeat(2500)));
        assert!(create_junction(&link, &target).is_err());
        assert!(
            fs::symlink_metadata(&link).is_err(),
            "no stray directory is left behind"
        );
    }

    #[test]
    fn free_space_of_an_existing_dir_is_known_and_a_missing_one_is_not() {
        let t = tempfile::TempDir::new().unwrap();
        assert!(free_space(t.path()).is_some_and(|n| n > 0));
        assert_eq!(free_space(&t.path().join("missing")), None);
    }

    #[test]
    fn reparse_points_are_recognised_without_following_them() {
        let t = tempfile::TempDir::new().unwrap();
        let real = t.path().join("real");
        fs::create_dir(&real).unwrap();
        fs::write(real.join("f.txt"), "x").unwrap();
        let link = t.path().join("link");
        create_junction(&link, &real).unwrap();
        let meta = |p: &Path| fs::symlink_metadata(p).unwrap();
        assert!(is_reparse_point(&meta(&link)));
        assert!(!is_reparse_point(&meta(&real)));
        assert!(!is_reparse_point(&meta(&real.join("f.txt"))));
        remove_junction(&link).unwrap();
    }
}
