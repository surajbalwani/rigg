//! Minimal Win32 bindings for the shim (declared by hand: no extra crates).

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

type Handle = *mut c_void;

const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;
const INVALID_FILE_ATTRIBUTES: u32 = u32::MAX;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;

#[repr(C)]
#[derive(Default)]
struct BasicLimit {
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
struct IoCounters {
    counts: [u64; 6],
}

#[repr(C)]
#[derive(Default)]
struct ExtendedLimit {
    basic: BasicLimit,
    io: IoCounters,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetConsoleCtrlHandler(
        handler: Option<unsafe extern "system" fn(u32) -> i32>,
        add: i32,
    ) -> i32;
    fn CreateJobObjectW(attrs: *const c_void, name: *const u16) -> Handle;
    fn SetInformationJobObject(job: Handle, class: i32, info: *const c_void, len: u32) -> i32;
    fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
    fn GetFileAttributesW(name: *const u16) -> u32;
}

/// The child receives Ctrl+C / Ctrl+Break itself (it shares the console); the
/// shim must stay alive to report the child's exit code, so it ignores them.
/// A handler (rather than `SetConsoleCtrlHandler(NULL, TRUE)`) is used on
/// purpose: the "ignore" flag would be inherited by the child.
pub fn ignore_ctrl_c() {
    unsafe extern "system" fn handler(_ctrl_type: u32) -> i32 {
        1 // handled: do not terminate
    }
    // SAFETY: plain Win32 call with a valid handler function pointer.
    unsafe {
        SetConsoleCtrlHandler(Some(handler), 1);
    }
}

/// A job object that kills everything assigned to it when the last handle to
/// it closes (i.e. when the shim dies, however it dies).
pub struct KillOnCloseJob(Handle);

impl KillOnCloseJob {
    pub fn new() -> Option<Self> {
        // SAFETY: null attributes/name are allowed.
        let job = unsafe { CreateJobObjectW(core::ptr::null(), core::ptr::null()) };
        if job.is_null() {
            return None;
        }
        let this = KillOnCloseJob(job);
        this.set_kill_on_close(true).then_some(this)
    }

    fn set_kill_on_close(&self, on: bool) -> bool {
        let mut info = ExtendedLimit::default();
        if on {
            info.basic.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        }
        // SAFETY: `info` is a valid JOBOBJECT_EXTENDED_LIMIT_INFORMATION.
        unsafe {
            SetInformationJobObject(
                self.0,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                (&raw const info).cast(),
                size_of::<ExtendedLimit>() as u32,
            ) != 0
        }
    }

    /// Assign a process; failure (e.g. a parent job that cannot be nested)
    /// is silently ignored.
    pub fn assign(&self, process: *mut c_void) {
        // SAFETY: both handles are valid for the duration of the call.
        unsafe {
            AssignProcessToJobObject(self.0, process);
        }
    }

    /// Called after the child exited normally: let any intentionally
    /// detached descendants (daemons, background servers) outlive the shim.
    pub fn release(&self) {
        self.set_kill_on_close(false);
    }
}

fn attrs(path: &Path) -> u32 {
    let w: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `w` is NUL-terminated.
    unsafe { GetFileAttributesW(w.as_ptr()) }
}

/// Cheap existence checks (one syscall, no handle opened).
pub fn is_dir(path: &Path) -> bool {
    let a = attrs(path);
    a != INVALID_FILE_ATTRIBUTES && a & FILE_ATTRIBUTE_DIRECTORY != 0
}

pub fn exists(path: &Path) -> bool {
    attrs(path) != INVALID_FILE_ATTRIBUTES
}
