use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn collect_files(dir: &Path, base: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let ft = meta.file_type();
        if ft.is_symlink() {
            println!("cargo:warning=build.rs symlink atlandı: {}", path.display());
            continue;
        }
        if ft.is_dir() {
            println!("cargo:rerun-if-changed={}", path.display());
            collect_files(&path, base, out);
        } else if ft.is_file() {
            println!("cargo:rerun-if-changed={}", path.display());
            if let Ok(rel) = path.strip_prefix(base) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                out.push((rel_str, path));
            }
        }
    }
}

fn find_windows_rc_exe() -> Option<PathBuf> {
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if !kits.is_dir() {
        return None;
    }
    let mut versions: Vec<PathBuf> = fs::read_dir(kits)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    for ver in versions.into_iter().rev() {
        let rc = ver.join("x64").join("rc.exe");
        if rc.is_file() {
            return Some(rc);
        }
    }
    None
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);

    // Windows EXE icine dogrudan minus.ico gom (ek crate gerektirmeden)
    #[cfg(target_os = "windows")]
    {
        let ico_path = manifest_dir.join("minus.ico");
        if ico_path.is_file() {
            println!("cargo:rerun-if-changed={}", ico_path.display());
            if let Some(rc_exe) = find_windows_rc_exe() {
                let ico_escaped = ico_path.to_string_lossy().replace('\\', "\\\\");
                let rc_file = out_dir.join("minus_app.rc");
                let res_file = out_dir.join("minus_app.res");
                let rc_content = format!("1 ICON \"{ico_escaped}\"\n");
                match fs::write(&rc_file, rc_content) {
                    Ok(()) => {
                        let status = Command::new(&rc_exe)
                            .args([
                                "/nologo",
                                "/fo",
                                &res_file.to_string_lossy(),
                                &rc_file.to_string_lossy(),
                            ])
                            .status();
                        match status {
                            Ok(s) if s.success() && res_file.is_file() => {
                                println!("cargo:rustc-link-arg-bins={}", res_file.display());
                            }
                            Ok(s) => {
                                println!(
                                    "cargo:warning=rc.exe başarısız oldu (çıkış={:?}); EXE ikonu gömülemedi.",
                                    s.code()
                                );
                            }
                            Err(e) => {
                                println!("cargo:warning=rc.exe çalıştırılamadı ({e}); EXE ikonu gömülemedi.");
                            }
                        }
                    }
                    Err(e) => {
                        println!("cargo:warning=minus_app.rc yazılamadı ({e}); EXE ikonu gömülemedi.");
                    }
                }
            } else {
                println!("cargo:warning=Windows Kits rc.exe bulunamadı; EXE ikonu gömülemedi.");
            }
        }
    }

    // crates/app/ -> ui-dist (tercih), sonra ../../../web/dist
    let root_dir = manifest_dir.join("..").join("..").join("..");
    let c1 = manifest_dir.join("ui-dist");
    let c2 = root_dir.join("web").join("dist");
    let dist_dir = if c1.join("index.html").exists() {
        c1
    } else {
        c2
    };

    println!("cargo:rerun-if-changed={}", dist_dir.display());

    let mut files = Vec::new();
    collect_files(&dist_dir, &dist_dir, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0));

    assert!(
        files.iter().any(|(rel, _)| rel == "index.html"),
        "web/dist/index.html bulunamadi: {}",
        dist_dir.display()
    );

    let dest = out_dir.join("embedded_ui.rs");

    let mut code = String::new();
    code.push_str("pub fn get_embedded_asset(path: &str) -> Option<&'static [u8]> {\n");
    code.push_str("    match path {\n");
    for (rel, abs) in &files {
        let abs_clean = abs
            .canonicalize()
            .unwrap_or_else(|_| abs.clone())
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('\\', "/");
        code.push_str(&format!(
            "        {rel:?} => Some(include_bytes!({abs_clean:?})),\n"
        ));
    }
    code.push_str("        _ => None,\n");
    code.push_str("    }\n");
    code.push_str("}\n");

    fs::write(&dest, code)?;
    Ok(())
}
