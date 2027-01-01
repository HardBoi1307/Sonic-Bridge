// Embeds the Sonic Bridge v9.3 app icon and Windows VERSIONINFO metadata into SonicBridge.exe
// Works seamlessly on both Linux->Windows MinGW cross-compilation (x86_64-w64-mingw32-windres)
// and native Windows MSVC builds (rc.exe on GitHub Actions / local Visual Studio).

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=sonicbridge.rc");
    println!("cargo:rerun-if-changed=../../assets/sonicbridge.ico");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let rc_file = manifest_dir.join("sonicbridge.rc");

    if target_env == "gnu" {
        let res_obj = out_dir.join("sonicbridge_res.o");
        let windres = env::var("WINDRES").unwrap_or_else(|_| "x86_64-w64-mingw32-windres".to_string());
        let status = Command::new(&windres)
            .args([
                "-O",
                "coff",
                "-i",
                rc_file.to_str().unwrap(),
                "-o",
                res_obj.to_str().unwrap(),
            ])
            .current_dir(&manifest_dir)
            .status();

        if let Ok(st) = status {
            if st.success() {
                println!("cargo:rustc-link-arg={}", res_obj.display());
            }
        }
    } else if target_env == "msvc" {
        let res_file = out_dir.join("sonicbridge.res");
        let status = Command::new("rc.exe")
            .args([
                "/nologo",
                "/fo",
                res_file.to_str().unwrap(),
                rc_file.to_str().unwrap(),
            ])
            .current_dir(&manifest_dir)
            .status();

        if let Ok(st) = status {
            if st.success() {
                println!("cargo:rustc-link-arg={}", res_file.display());
            }
        }
    }
}
