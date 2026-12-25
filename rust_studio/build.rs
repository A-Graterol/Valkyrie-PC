use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=valkyrie_studio.manifest");
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=../ui/valkyrie_pc.ico");
    println!("cargo:rerun-if-changed=../ui/valkyrie_logo.png");
    println!("cargo:rerun-if-changed=../ui/index.html");
    println!("cargo:rerun-if-changed=../ui/styles.css");
    println!("cargo:rerun-if-changed=../ui/app.js");
    println!("cargo:rerun-if-changed=../ui/icons");

    // En perfiles debug/test no incrustamos requireAdministrator para que `cargo test`
    // pueda ejecutarse sin elevación UAC (os error 740). En release SIEMPRE se incrusta.
    let profile = env::var("PROFILE").unwrap_or_default();
    if profile != "release" {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    if target_env == "msvc" {
        let res_file = out_dir.join("valkyrie_res.res");
        let status = Command::new("rc.exe")
            .args(["/nologo", "/fo", res_file.to_str().unwrap(), "app.rc"])
            .status();
        if let Ok(st) = status {
            if st.success() {
                println!("cargo:rustc-link-arg={}", res_file.display());
                return;
            }
        }
    }

    let res_obj = out_dir.join("valkyrie_res.o");
    // Usar windres de llvm-mingw (en PATH) para compilar el manifiesto requireAdministrator + icono .ico
    let status = Command::new("x86_64-w64-mingw32-windres")
        .args(["app.rc", "-O", "coff", "-o", res_obj.to_str().unwrap()])
        .status()
        .or_else(|_| {
            Command::new("llvm-windres")
                .args(["app.rc", "-O", "coff", "-o", res_obj.to_str().unwrap()])
                .status()
        });

    if let Ok(st) = status {
        if st.success() {
            println!("cargo:rustc-link-arg={}", res_obj.display());
        } else {
            panic!("windres falló al compilar el manifiesto de Administrador");
        }
    } else {
        panic!("No se encontró windres/rc.exe en PATH para incrustar requireAdministrator");
    }
}
