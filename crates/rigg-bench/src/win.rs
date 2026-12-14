//! Raw Win32 bindings used by the benchmark harness.

use std::ffi::c_void;

pub type Handle = *mut c_void;

pub const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
pub const CTRL_BREAK_EVENT: u32 = 1;
const SYNCHRONIZE: u32 = 0x0010_0000;
const TOKEN_QUERY: u32 = 0x0008;
const TOKEN_ELEVATION: u32 = 20;
pub const WAIT_OBJECT_0: u32 = 0;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GenerateConsoleCtrlEvent(event: u32, group: u32) -> i32;
    fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
    fn AllocConsole() -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
    fn CloseHandle(h: Handle) -> i32;
    fn GetCurrentProcess() -> Handle;
    fn TerminateProcess(h: Handle, code: u32) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(
        token: Handle,
        class: u32,
        info: *mut c_void,
        len: u32,
        returned: *mut u32,
    ) -> i32;
}

/// Send CTRL_BREAK to the process group whose id is `pid`.
pub fn send_ctrl_break(pid: u32) -> bool {
    // SAFETY: plain Win32 call.
    unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid) != 0 }
}

/// Make sure this process has a console (needed to deliver console events).
pub fn ensure_console() -> bool {
    let mut pid = 0u32;
    // SAFETY: `pid` is a valid out buffer of one element.
    unsafe {
        if GetConsoleProcessList(&mut pid, 1) != 0 {
            return true;
        }
        AllocConsole() != 0 && GetConsoleProcessList(&mut pid, 1) != 0
    }
}

/// Wait up to `ms` for process `pid` to disappear. `true` if it is gone.
pub fn wait_process_gone(pid: u32, ms: u32) -> bool {
    // SAFETY: handle is closed before returning.
    unsafe {
        let h = OpenProcess(SYNCHRONIZE, 0, pid);
        if h.is_null() {
            return true; // cannot be opened: no such process
        }
        let r = WaitForSingleObject(h, ms);
        CloseHandle(h);
        r == WAIT_OBJECT_0
    }
}

/// Forcefully end a process by id (cleanup of stray test processes).
pub fn kill_pid(pid: u32) {
    // SAFETY: handle is closed before returning. 0x0001 = PROCESS_TERMINATE.
    unsafe {
        let h = OpenProcess(0x0001, 0, pid);
        if !h.is_null() {
            TerminateProcess(h, 1);
            CloseHandle(h);
        }
    }
}

/// Whether the current process token is elevated (running as administrator).
pub fn is_elevated() -> Option<bool> {
    // SAFETY: standard token query; handle closed afterwards.
    unsafe {
        let mut token: Handle = core::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let mut elevation = 0u32;
        let mut ret = 0u32;
        let ok = GetTokenInformation(
            token,
            TOKEN_ELEVATION,
            (&raw mut elevation).cast(),
            4,
            &mut ret,
        );
        CloseHandle(token);
        (ok != 0).then_some(elevation != 0)
    }
}
