fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        // The editor's development view needs more than the default 1 MiB stack.
        println!("cargo:rustc-link-arg=-zstack-size=4194304");
    }
}
