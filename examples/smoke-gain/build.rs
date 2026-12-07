fn main() {
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        println!("cargo:rustc-cdylib-link-arg=--export-table");
        println!("cargo:rustc-cdylib-link-arg=--growable-table");
        println!("cargo:rustc-cdylib-link-arg=--export=clap_entry");
        println!("cargo:rustc-cdylib-link-arg=--export=malloc");
        println!("cargo:rustc-cdylib-link-arg=--export=free");
    }
    if std::env::var_os("CARGO_FEATURE_BACKEND_WGPU").is_some()
        || std::env::var_os("CARGO_FEATURE_BACKEND_GL").is_some()
    {
        aura_build::compile("ui/main.slint").expect("slint compile");
    }
}
