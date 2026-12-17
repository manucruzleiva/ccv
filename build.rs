// Embeds the app icon and version info in ccv.exe (MSVC toolchain only, so
// cross-checks from Linux still build), and checks the bundled ffmpeg exists
// when the `bundled-ffmpeg` feature is on.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var_os("CARGO_FEATURE_BUNDLED_FFMPEG").is_some() {
        for f in ["bin/ffmpeg.exe", "bin/ffplay.exe"] {
            println!("cargo:rerun-if-changed={f}");
            assert!(std::path::Path::new(f).is_file(), "bundled-ffmpeg needs {f}");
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
