use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

/// Generates a 64x64 32-bit BGRA BMP-encoded ICO (with our exact 3-bar circle SonicBridge logo)
/// and embeds it as Win32 PE resource ID 1 via windres so File Explorer & Windows 11 Taskbar
/// show the crisp SonicBridge logo instead of a generic icon!
fn build_logo_ico(path: &PathBuf) {
    let size: usize = 64;
    let half = (size as f32 - 1.0) * 0.5;
    let rad = half - 0.5;

    // 32-bit BGRA bottom-up pixels for ICO BMP DIB
    let mut pixels = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let nx = (x as f32 - half) / rad;
            let ny = (y as f32 - half) / rad;
            let dist = (nx * nx + ny * ny).sqrt();
            // ICO DIB is bottom-up
            let dst_y = size - 1 - y;
            let idx = (dst_y * size + x) * 4;
            if dist <= 1.0 {
                let aa = ((1.0 - dist) * rad).clamp(0.0, 1.0);
                let in_b1 = (nx - (-0.42)).abs() <= 0.11 && ny.abs() <= 0.28;
                let in_b2 = (nx - 0.00).abs() <= 0.11 && ny.abs() <= 0.56;
                let in_b3 = (nx - 0.42).abs() <= 0.11 && ny.abs() <= 0.41;
                if in_b1 || in_b2 || in_b3 {
                    pixels[idx] = 255; // B
                    pixels[idx + 1] = 255; // G
                    pixels[idx + 2] = 255; // R
                    pixels[idx + 3] = (255.0 * aa) as u8;
                } else {
                    let t = ((ny + 1.0) * 0.5).clamp(0.0, 1.0);
                    pixels[idx] = 255; // B
                    pixels[idx + 1] = (132.0 + t * 44.0) as u8; // G
                    pixels[idx + 2] = (14.0 + t * 18.0) as u8; // R
                    pixels[idx + 3] = (255.0 * aa) as u8;
                }
            }
        }
    }

    // AND mask (1 bit per pixel, padded to 4-byte rows -> 8 bytes/row * 64 = 512 bytes)
    let and_mask = vec![0u8; (size / 8) * size];
    let dib_size = 40 + pixels.len() + and_mask.len();

    let mut ico = Vec::with_capacity(6 + 16 + dib_size);
    // ICONDIR header
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // type = 1 (ICO)
    ico.extend_from_slice(&1u16.to_le_bytes()); // count = 1

    // ICONDIRENTRY
    ico.push(size as u8); // width
    ico.push(size as u8); // height
    ico.push(0); // color count
    ico.push(0); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // planes
    ico.extend_from_slice(&32u16.to_le_bytes()); // bit count
    ico.extend_from_slice(&(dib_size as u32).to_le_bytes()); // bytes in res
    ico.extend_from_slice(&(22u32).to_le_bytes()); // image offset

    // BITMAPINFOHEADER (40 bytes)
    ico.extend_from_slice(&40u32.to_le_bytes());
    ico.extend_from_slice(&(size as i32).to_le_bytes());
    ico.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // height * 2 (XOR + AND)
    ico.extend_from_slice(&1u16.to_le_bytes()); // planes
    ico.extend_from_slice(&32u16.to_le_bytes()); // bpp
    ico.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    ico.extend_from_slice(&((pixels.len() + and_mask.len()) as u32).to_le_bytes());
    ico.extend_from_slice(&0i32.to_le_bytes());
    ico.extend_from_slice(&0i32.to_le_bytes());
    ico.extend_from_slice(&0u32.to_le_bytes());
    ico.extend_from_slice(&0u32.to_le_bytes());

    ico.extend_from_slice(&pixels);
    ico.extend_from_slice(&and_mask);

    fs::write(path, ico).expect("failed to write sonicbridge.ico");
}

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let ico_path = out_dir.join("sonicbridge.ico");
    let rc_path = out_dir.join("sonicbridge.rc");
    let res_obj = out_dir.join("sonicbridge_res.o");

    build_logo_ico(&ico_path);
    fs::write(&rc_path, "1 ICON \"sonicbridge.ico\"\n").expect("write rc");

    let windres = if Command::new("x86_64-w64-mingw32-windres")
        .arg("--version")
        .output()
        .is_ok()
    {
        "x86_64-w64-mingw32-windres"
    } else {
        "windres"
    };

    let status = Command::new(windres)
        .current_dir(&out_dir)
        .args(["sonicbridge.rc", "-O", "coff", "-o", "sonicbridge_res.o"])
        .status();

    if let Ok(st) = status {
        if st.success() {
            println!("cargo:rustc-link-arg={}", res_obj.display());
        }
    }
}
