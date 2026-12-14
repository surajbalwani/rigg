//! Does nothing and exits with the code in its first argument (default 0).
//! Accepts decimal or `0x` hex, so NTSTATUS-style codes can be tested.

fn main() {
    let code = std::env::args()
        .nth(1)
        .and_then(|a| match a.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => a.parse::<u32>().ok(),
        })
        .unwrap_or(0);
    std::process::exit(code as i32);
}
