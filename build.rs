#[cfg(target_os = "windows")]
use std::fs;
#[cfg(target_os = "windows")]
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(target_os = "windows")]
    copy_webview2_loader();
}

#[cfg(target_os = "windows")]
fn copy_webview2_loader() {
    let Ok(out_dir) = std::env::var("OUT_DIR") else {
        return;
    };
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let arch_dir = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => "x64",
    };

    // OUT_DIR is <target>/<profile>/build/<pkg>-<hash>/out -> ancestor(3) is <target>/<profile>
    let Some(profile_dir) = Path::new(&out_dir).ancestors().nth(3) else {
        return;
    };

    if let Some(dll_path) = find_webview2_loader(profile_dir, arch_dir) {
        let profile_dest = profile_dir.join("WebView2Loader.dll");
        let _ = fs::copy(&dll_path, profile_dest);

        if !manifest_dir.is_empty() {
            let root_dest = Path::new(&manifest_dir).join("WebView2Loader.dll");
            let _ = fs::copy(&dll_path, root_dest);
        }
    }
}

#[cfg(target_os = "windows")]
fn find_webview2_loader(profile_dir: &Path, arch_dir: &str) -> Option<PathBuf> {
    let build_dir = profile_dir.join("build");
    let entries = fs::read_dir(build_dir).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with("webview2-com-sys") {
            let candidate = entry
                .path()
                .join("out")
                .join(arch_dir)
                .join("WebView2Loader.dll");
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    None
}
