fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // Chromium's library sits next to the binary, where the loader doesn't look by itself.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo::rustc-link-arg-bins=-Wl,-rpath,$ORIGIN");
    }
}
