// Builds the Windows resources. The version comes from Cargo.toml only: the
// numbers in app.rc and app.manifest are replaced here before windres runs.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn rewrite(src: &str, full: &str, dotted: &str) -> String {
    src.lines()
        .map(|line| {
            let t = line.trim();
            if t.starts_with("FILEVERSION") {
                format!("FILEVERSION {}", dotted)
            } else if t.starts_with("PRODUCTVERSION") {
                format!("PRODUCTVERSION {}", dotted)
            } else if t.starts_with("VALUE \"FileVersion\"") {
                format!("            VALUE \"FileVersion\", \"{}\"", full)
            } else if t.starts_with("VALUE \"ProductVersion\"") {
                format!("            VALUE \"ProductVersion\", \"{}\"", full)
            } else if t.contains("assemblyIdentity version=") {
                format!(
                    "  <assemblyIdentity version=\"{}\" processorArchitecture=\"*\" name=\"PcBase\" type=\"win32\"/>",
                    full
                )
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=app.ico");
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=Cargo.toml");

    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("gnu") {
        return;
    }
    let ver = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string());
    let parts: Vec<u32> = ver.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    let n = |i: usize| parts.get(i).copied().unwrap_or(0);
    let full = format!("{}.{}.{}.0", n(0), n(1), n(2));
    let dotted = format!("{},{},{},0", n(0), n(1), n(2));

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let src = Path::new(".");
    let rc = rewrite(&fs::read_to_string(src.join("app.rc")).unwrap_or_default(), &full, &dotted);
    let manifest = rewrite(&fs::read_to_string(src.join("app.manifest")).unwrap_or_default(), &full, &dotted);
    let rc_out = out_dir.join("app.rc");
    let _ = fs::write(&rc_out, rc);
    let _ = fs::write(out_dir.join("app.manifest"), manifest);

    let res = out_dir.join("app.res.o");
    let status = Command::new("windres")
        .arg("-i")
        .arg(&rc_out)
        .arg("-I")
        .arg(&out_dir)
        .arg("-I")
        .arg(src)
        .arg("-o")
        .arg(&res)
        .status();
    match status {
        Ok(s) if s.success() => {
            println!("cargo:rustc-link-arg={}", res.display());
        }
        _ => {
            println!("cargo:warning=windres did not compile app.rc");
        }
    }
}
