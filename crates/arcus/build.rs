fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // Chromium's library sits next to the binary, where the loader doesn't look by itself.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo::rustc-link-arg-bins=-Wl,-rpath,$ORIGIN");
    }
    // Windows gives a program's first thread 1 MiB of stack. Chromium's helpers run on it and need the 8 MiB that
    // CEF sets for its own programs.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo::rustc-link-arg-bins=/STACK:0x800000");
    }
}
