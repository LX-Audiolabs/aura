fn main() {
    aura_build::emit_webclap_link_args();
    if std::env::var_os("CARGO_FEATURE_BACKEND_WGPU").is_some()
        || std::env::var_os("CARGO_FEATURE_BACKEND_GL").is_some()
    {
        aura_build::compile("ui/main.slint").expect("slint compile");
    }
}
