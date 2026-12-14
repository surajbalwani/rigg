//! Process-lifetime checks: job object, exit codes, Ctrl+Break delivery.

use crate::common::*;
use crate::win;
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub fn run_ctrlc(l: &Layout) -> Result<Vec<Check>, String> {
    let mut checks = Vec::new();
    checks.push(job_kill(l)?);
    checks.extend(exit_codes(l)?);
    checks.extend(ctrl_break(l)?);
    Ok(checks)
}

/// (1) Killing the shim must take the node child with it.
fn job_kill(l: &Layout) -> Result<Check, String> {
    let marker = l.work.join("child-pid.txt");
    let _ = std::fs::remove_file(&marker);
    let js_path = marker.to_string_lossy().replace('\\', "/");
    let script = format!(
        "require('fs').writeFileSync('{js_path}', String(process.pid)); setInterval(()=>{{}},1000)"
    );
    let mut cmd = l.shim_cmd(&l.home, "node");
    cmd.args(["-e", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut shim = cmd.spawn().map_err(|e| e.to_string())?;
    let start = Instant::now();
    let pid = loop {
        if let Some(p) = std::fs::read_to_string(&marker)
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
        {
            break p;
        }
        if start.elapsed() > Duration::from_secs(15) {
            let _ = shim.kill();
            return Ok(Check::new(
                "job object: child dies when shim is killed",
                false,
                "node child never started",
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let _ = shim.kill(); // TerminateProcess on the shim
    let _ = shim.wait();
    let t = Instant::now();
    let gone = win::wait_process_gone(pid, 2000);
    let took = ms(t.elapsed());
    if !gone {
        win::kill_pid(pid);
    }
    let _ = std::fs::remove_file(&marker);
    Ok(Check::new(
        "job object: child dies when shim is killed",
        gone,
        if gone {
            format!("node pid {pid} gone {took:.0} ms after TerminateProcess(shim)")
        } else {
            format!("node pid {pid} still alive 2 s after the shim was killed (orphaned)")
        },
    ))
}

/// (2) Exit codes pass through exactly.
fn exit_codes(l: &Layout) -> Result<Vec<Check>, String> {
    let mut out = Vec::new();
    let t = Duration::from_secs(20);
    let cases: Vec<(&str, Command, u32)> = vec![
        (
            "node process.exit(42)",
            {
                let mut c = l.shim_cmd(&l.home, "node");
                c.args(["-e", "process.exit(42)"]);
                c
            },
            42,
        ),
        (
            "node uncaught throw",
            {
                let mut c = l.shim_cmd(&l.home, "node");
                c.args(["-e", "throw new Error('x')"]);
                c
            },
            1,
        ),
        (
            "child exits 0xC000013A (STATUS_CONTROL_C_EXIT)",
            {
                let mut c = l.shim_cmd(&l.home_noop, "node");
                c.arg("0xC000013A");
                c
            },
            0xC000_013A,
        ),
        (
            "child exits 0xDEADBEEF",
            {
                let mut c = l.shim_cmd(&l.home_noop, "node");
                c.arg("0xDEADBEEF");
                c
            },
            0xDEAD_BEEF,
        ),
        (
            "child exits 0",
            {
                let mut c = l.shim_cmd(&l.home_noop, "node");
                c.arg("0");
                c
            },
            0,
        ),
    ];
    for (name, mut cmd, expect) in cases {
        let r = run(&mut cmd, t).map_err(|e| e.to_string())?;
        let ok = r.code == Some(expect) && !r.timed_out;
        out.push(Check::new(
            format!("exit code: {name}"),
            ok,
            format!(
                "got {} expected {expect:#010X}",
                r.code.map_or("none".into(), |c| format!("{c:#010X}"))
            ),
        ));
    }
    Ok(out)
}

/// Spawn in its own process group, wait for "ready", send CTRL_BREAK to the
/// group, return (exit code, stdout).
fn break_scenario(mut cmd: Command, script: &str) -> Result<(Option<u32>, String), String> {
    cmd.args(["-e", script])
        .creation_flags(win::CREATE_NEW_PROCESS_GROUP)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel::<String>();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut lines = Vec::new();
    let ready = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                let is_ready = line.trim() == "ready";
                lines.push(line);
                if is_ready {
                    break;
                }
            }
            Err(_) if ready.elapsed() > Duration::from_secs(15) => {
                let _ = child.kill();
                return Err("child never printed 'ready'".into());
            }
            Err(_) => {}
        }
    }
    // Give a shim a moment to have assigned the job and started waiting.
    std::thread::sleep(Duration::from_millis(300));
    if !win::send_ctrl_break(child.id()) {
        let _ = child.kill();
        return Err("GenerateConsoleCtrlEvent failed".into());
    }
    let start = Instant::now();
    let code = loop {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            break st.code().map(|c| c as u32);
        }
        if start.elapsed() > Duration::from_secs(8) {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let _ = reader.join();
    lines.extend(rx.try_iter());
    Ok((code, lines.join("\n")))
}

fn ctrl_break(l: &Layout) -> Result<Vec<Check>, String> {
    if !win::ensure_console() {
        return Ok(vec![Check::new(
            "ctrl+break delivery",
            false,
            "SKIPPED: no console available to send console events (see manual test in the report)",
        )]);
    }
    let real = Path::new(r"C:\Program Files\nodejs\node.exe");
    let scenarios = [
        (
            "default handler",
            "console.log('ready');setInterval(()=>{},1000)",
        ),
        (
            "SIGBREAK handler exits 7",
            "process.on('SIGBREAK',()=>{console.log('got-sigbreak');process.exit(7)});console.log('ready');setInterval(()=>{},1000)",
        ),
    ];
    let mut out = Vec::new();
    for (name, script) in scenarios {
        let mut direct = Command::new(real);
        direct.current_dir(&l.work);
        let d = break_scenario(direct, script);
        let s = break_scenario(l.shim_cmd(&l.home, "node"), script);
        match (d, s) {
            (Ok((dc, dout)), Ok((sc, sout))) => {
                let handled = name.contains("handler exits");
                let ok = dc == sc
                    && sc.is_some()
                    && dout == sout
                    && (!handled || (sc == Some(7) && sout.contains("got-sigbreak")));
                let f = |c: Option<u32>| c.map_or("timeout".to_string(), |c| format!("{c:#010X}"));
                out.push(Check::new(
                    format!("ctrl+break: {name}"),
                    ok,
                    format!(
                        "direct exit {} / shim exit {}; output identical: {}",
                        f(dc),
                        f(sc),
                        dout == sout
                    ),
                ));
            }
            (d, s) => out.push(Check::new(
                format!("ctrl+break: {name}"),
                false,
                format!("direct: {:?}, shim: {:?}", d.err(), s.err()),
            )),
        }
    }
    Ok(out)
}
