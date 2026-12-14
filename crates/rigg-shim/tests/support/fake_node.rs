// A tiny stand-in for node.exe, compiled with plain `rustc` by the shim tests.
// Behavior is chosen with environment variables so the command line stays exactly what the
// shim passed through:
//   FAKE_NODE_MODE = dump | stdin | major | sleep | (anything else: just exit)
//   FAKE_NODE_CODE = exit code (decimal, or 0x-hex for codes above i32::MAX)
//   FAKE_NODE_VAR  = environment variable to print in `dump` mode
use std::io::{Read, Write};

fn main() {
    let mode = std::env::var("FAKE_NODE_MODE").unwrap_or_default();
    let code: i32 = match std::env::var("FAKE_NODE_CODE") {
        Ok(v) => match v.strip_prefix("0x") {
            Some(h) => u32::from_str_radix(h, 16).unwrap() as i32,
            None => v.parse().unwrap(),
        },
        Err(_) => 0,
    };
    match mode.as_str() {
        "dump" => {
            let exe = std::env::current_exe().unwrap();
            println!("EXE={}", exe.display());
            println!("CWD={}", std::env::current_dir().unwrap().display());
            println!("PATH={}", std::env::var("PATH").unwrap_or_default());
            if let Ok(name) = std::env::var("FAKE_NODE_VAR") {
                println!("VAR={}", std::env::var(&name).unwrap_or_else(|_| "<unset>".into()));
            }
            let args: Vec<_> = std::env::args_os().skip(1).collect();
            println!("NARGS={}", args.len());
            for (i, a) in args.iter().enumerate() {
                match a.to_str() {
                    Some(s) => println!("ARG{i}={s:?}"),
                    None => println!("ARG{i}=<not unicode>"),
                }
            }
        }
        "stdin" => {
            let mut data = Vec::new();
            std::io::stdin().read_to_end(&mut data).unwrap();
            let mut out = std::io::stdout();
            out.write_all(b"OUT:").unwrap();
            out.write_all(&data).unwrap();
            out.flush().unwrap();
            let mut err = std::io::stderr();
            err.write_all(b"ERR:").unwrap();
            err.write_all(&data).unwrap();
            err.flush().unwrap();
        }
        "major" => {
            let exe = std::env::current_exe().unwrap();
            let name = exe.parent().unwrap().file_name().unwrap().to_string_lossy().into_owned();
            std::process::exit(name.split('.').next().unwrap().parse().unwrap());
        }
        "sleep" => {
            // Announce readiness, then wait until stdin closes (or forever).
            println!("READY");
            std::io::stdout().flush().unwrap();
            let mut sink = Vec::new();
            let _ = std::io::stdin().read_to_end(&mut sink);
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
        _ => {}
    }
    std::process::exit(code);
}
