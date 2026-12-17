// Embeds the app icon and version info in ccv.exe (MSVC toolchain only, so
// cross-checks from Linux still build), and packs bin/ffmpeg.exe and
// bin/ffplay.exe when the `bundled-ffmpeg` feature is on.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var_os("CARGO_FEATURE_BUNDLED_FFMPEG").is_some() {
        // Deflated, the pair is well under half the size in the exe.
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        for name in ["ffmpeg.exe", "ffplay.exe"] {
            let src = format!("bin/{name}");
            println!("cargo:rerun-if-changed={src}");
            let raw = std::fs::read(&src).unwrap_or_else(|e| panic!("bundled-ffmpeg needs {src}: {e}"));
            let packed = miniz_oxide::deflate::compress_to_vec(&raw, 6);
            std::fs::write(out.join(format!("{name}.deflate")), packed).unwrap();
        }
    }
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "CCV - Capture Card Viewer");
        res.set("FileDescription", "CCV - Capture Card Viewer");
        res.compile().expect("embedding the exe icon failed");
    }
}
