use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let dist_dir = manifest_dir.join("../../apps/desktop/dist");
    let assets_dir = dist_dir.join("assets");

    println!("cargo:rerun-if-changed={}", dist_dir.display());

    let mut js_name = String::new();
    let mut css_name = String::new();

    if let Ok(entries) = fs::read_dir(&assets_dir) {
        for entry in entries.flatten() {
            let fname = entry.file_name().to_string_lossy().to_string();
            if fname.ends_with(".js") {
                js_name = fname;
            } else if fname.ends_with(".css") {
                css_name = fname;
            }
        }
    }

    let index_path = fs::canonicalize(dist_dir.join("index.html")).unwrap();
    let js_path = fs::canonicalize(assets_dir.join(&js_name)).unwrap();
    let css_path = fs::canonicalize(assets_dir.join(&css_name)).unwrap();

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let generated = format!(
        r#"
pub const INDEX_HTML: &[u8] = include_bytes!(r"{index}");
pub const JS_PATH: &str = "/assets/{js_name}";
pub const JS_BYTES: &[u8] = include_bytes!(r"{js}");
pub const CSS_PATH: &str = "/assets/{css_name}";
pub const CSS_BYTES: &[u8] = include_bytes!(r"{css}");
"#,
        index = index_path.display(),
        js_name = js_name,
        js = js_path.display(),
        css_name = css_name,
        css = css_path.display(),
    );

    fs::write(out_dir.join("embedded_ui.rs"), generated).unwrap();
}
