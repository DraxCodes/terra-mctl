fn main() {
    println!("cargo:rerun-if-changed=assets/branding/terra-mctl.ico");
    #[cfg(target_os = "windows")]
    {
        // Only embed Windows PE icon resources when targeting Windows (not wasm32 cross-builds).
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/branding/terra-mctl.ico");
            res.set("ProductName", "TERRA-MCTL");
            res.set(
                "FileDescription",
                "TERRA-MCTL — 1:1 WGS-84 Real-Time Planetary & Oceanic Observatory",
            );
            if let Err(err) = res.compile() {
                println!("cargo:warning=Could not embed Windows icon resource: {err}");
            }
        }
    }
}
