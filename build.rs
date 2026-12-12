use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=app.ico");
    println!("cargo:rerun-if-changed=app.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("app.res.o");
        let status = Command::new("windres")
            .arg("-i")
            .arg("app.rc")
            .arg("-o")
            .arg(&out)
            .status();
        match status {
            Ok(s) if s.success() => {
                println!("cargo:rustc-link-arg={}", out.display());
            }
            _ => {
                println!("cargo:warning=windres did not compile app.rc");
            }
        }
    }
}
