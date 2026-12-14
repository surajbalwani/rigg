//! Delay-load DLLs that only the cold error/fallback paths need (shell32 and
//! combase are pulled in by `dirs` for the known-folder lookup), so a normal
//! shim launch does not pay to load them.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
        for dll in ["shell32.dll", "combase.dll"] {
            println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}");
        }
    }
}
