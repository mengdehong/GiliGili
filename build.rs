fn main() {
    println!("cargo::rerun-if-changed=build.rs");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu")
    {
        const STACK_RESERVE: u32 = 16 * 1024 * 1024;
        println!("cargo::rustc-link-arg-bin=giligili=-Wl,--stack,{STACK_RESERVE}");
    }
}
