//! Self-Healing 2.0: Araç çalıştıktan sonra dönen işletim sistemi / dosya / komut hatalarını
//! 0 LLM çağrısı ile deterministik sınıflandırıp modele doğrudan kurtarma reçetesi üretir.

use minus_core::tool_names as tool;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolErrorKind {
    NotFound,
    EditTargetMismatch,
    PermissionOrLocked,
    CommandNotFound,
    JsonOrArgsInvalid,
    Timeout,
    SyntaxOrCompile,
    NetworkOrConnection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolErrorAdvice {
    pub kind: ToolErrorKind,
    pub hint: String,
}

/// Araç hata metnini deterministik sınıflandırır ve eyleme dönük tek satır kurtarma ipucu döndürür.
pub fn classify_tool_error(
    tool_name: &str,
    error_text: &str,
    posix_hint: Option<&str>,
) -> Option<ToolErrorAdvice> {
    let raw = error_text.trim();
    if raw.is_empty() {
        return None;
    }
    let low = raw.to_lowercase();
    let tn = tool_name.trim().to_ascii_lowercase();

    // 1. Düzenleme hedefi eşleşmeme (edit_file)
    if low.contains("target bulunamad")
        || low.contains("hedef metin bulunamad")
        || low.contains("old_string not found")
        || low.contains("not found in the file")
        || low.contains("eşleşen blok bulunamad")
        || (matches!(tn.as_str(), tool::EDIT_FILE | "patch_file")
            && !low.contains("dosya bulunamad")
            && !low.contains("os error 2)")
            && !low.contains("os error 3)")
            && (low.contains("bulunamadı") || low.contains("mismatch")))
    {
        return Some(ToolErrorAdvice {
            kind: ToolErrorKind::EditTargetMismatch,
            hint: "Dosyanın ilgili satırlarını read_file ile yeniden okuyup boşluk ve girintileri birebir eşleştir.".to_string(),
        });
    }

    // Çalışan bir programın açık tuttuğu dosya
    if low.contains("os error 32)") || low.contains("being used by another process") || low.contains("başka bir işlem tarafından") {
        return Some(ToolErrorAdvice {
            kind: ToolErrorKind::PermissionOrLocked,
            hint: "Dosyayı çalışan bir program açık tutuyor. Okumak için read_file ya da search_files kullan, onlar açık dosyayı da okur; yazacaksan önce o programın işi bitmeli.".to_string(),
        });
    }

    // 2. İzin reddi (os error 5)
    if low.contains("access is denied")
        || low.contains("permission denied")
        || low.contains("os error 5)")
        || low.contains("erişim engellendi")
    {
        return Some(ToolErrorAdvice {
            kind: ToolErrorKind::PermissionOrLocked,
            hint: "Bu konuma yazma izni yok. Kullanıcının kendi klasörlerinde çalış; yönetici izni gerçekten gerekiyorsa kullanıcıya söyle, aynı komutu yineleme.".to_string(),
        });
    }

    // 3. Dosya / klasör bulunamadı
    if low.contains("cannot find path")
        || low.contains("no such file or directory")
        || low.contains("system cannot find the file")
        || low.contains("system cannot find the path")
        || low.contains("os error 2)")
        || low.contains("os error 3)")
        || low.contains("dosya bulunamad")
        || low.contains("klasör bulunamad")
        || low.contains("yol bulunamad")
    {
        return Some(ToolErrorAdvice {
            kind: ToolErrorKind::NotFound,
            hint: "Önce find_files ile gerçek dosya/klasör yolunu doğrula.".to_string(),
        });
    }

    run_error_advice(&tn, &low, posix_hint)
}

/// Komut, zaman aşımı, derleme, ağ ve parametre hataları.
fn run_error_advice(tn: &str, low: &str, posix_hint: Option<&str>) -> Option<ToolErrorAdvice> {
    // 4. Komut bulunamadı / POSIX komutu
    if low.contains("is not recognized as the name of a cmdlet")
        || low.contains("commandnotfoundexception")
        || low.contains("not recognized as an internal or external command")
        || low.contains("komut bulunamad")
    {
        let hint = if let Some(ph) = posix_hint.map(str::trim).filter(|s| !s.is_empty()) {
            format!("Windows PowerShell karşılığı: {ph}")
        } else {
            "Kabuk PowerShell'dir (bash değil); dosya okuma, arama ve listeleme için powershell yerine doğrudan read_file, search_files veya list_directory araçlarını kullan.".to_string()
        };
        return Some(ToolErrorAdvice {
            kind: ToolErrorKind::CommandNotFound,
            hint,
        });
    }

    // 5. Zaman aşımı
    if low.contains("timed out")
        || low.contains("zaman aşımı")
        || low.contains("zaman asimi")
        || low.contains("deadline has elapsed")
    {
        return Some(ToolErrorAdvice {
            kind: ToolErrorKind::Timeout,
            hint: if tn == tool::POWERSHELL {
                "Komut zaman aşımına uğradı; uzun süren işlemi run_background_job ile arka planda başlat.".to_string()
            } else {
                "Karşı taraf zamanında yanıt vermedi; bir kez daha dene, yine olmazsa başka bir kaynak ya da araç kullan.".to_string()
            },
        });
    }

    // 6. Sözdizimi veya derleme hatası
    if low.contains("syntaxerror")
        || low.contains("indentationerror")
        || low.contains("could not compile")
        || low.contains("error[e0")
        || low.contains("unexpected token")
    {
        return Some(ToolErrorAdvice {
            kind: ToolErrorKind::SyntaxOrCompile,
            hint: "Derleyici/sözdizimi hata satırını okuyup ilgili dosyayı read_file ile incele ve yalnızca hatalı satırı düzelt.".to_string(),
        });
    }

    // 7. Ağ / bağlantı hatası
    if low.contains("connection refused")
        || low.contains("actively refused it")
        || low.contains("failed to connect")
        || low.contains("dns error")
        || low.contains("bağlantı reddedildi")
    {
        return Some(ToolErrorAdvice {
            kind: ToolErrorKind::NetworkOrConnection,
            hint: "Hedef servis kapalı veya port erişilemez olabilir; önce servis/port durumunu doğrula.".to_string(),
        });
    }

    // 8. JSON / eksik parametre hatası
    if low.contains("missing field")
        || low.contains("invalid json")
        || low.contains("geçersiz json")
        || low.contains("gerekli parametre")
        || low.contains("invalid arguments")
    {
        return Some(ToolErrorAdvice {
            kind: ToolErrorKind::JsonOrArgsInvalid,
            hint: "Araç şemasındaki zorunlu alan adlarını ve geçerli JSON biçimini kontrol edip tekrar çağır.".to_string(),
        });
    }

    None
}

/// Model bağlamına eklenecek standart tek satır kurtarma ipucu bloğu.
pub fn format_recovery_hint(
    tool_name: &str,
    error_text: &str,
    posix_hint: Option<&str>,
) -> Option<String> {
    let adv = classify_tool_error(tool_name, error_text, posix_hint)?;
    Some(format!("[KURTARMA İPUCU: {}]", adv.hint))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_advisor_classifies_real_windows_and_tool_errors() {
        let cases: &[(&str, &str, Option<&str>, ToolErrorKind)] = &[
            ("read_file", "Cannot find path 'C:\\foo\\bar.rs' because it does not exist.", None, ToolErrorKind::NotFound),
            ("read_file", "No such file or directory (os error 2)", None, ToolErrorKind::NotFound),
            ("edit_file", "Target bulunamadı: aranan blok dosyada yok.", None, ToolErrorKind::EditTargetMismatch),
            ("edit_file", "Dosya bulunamadı: a.txt", None, ToolErrorKind::NotFound),
            ("edit_file", "old_string not found in file", None, ToolErrorKind::EditTargetMismatch),
            ("write_file", "Access is denied. (os error 5)", None, ToolErrorKind::PermissionOrLocked),
            ("write_file", "The process cannot access the file because it is being used by another process. (os error 32)", None, ToolErrorKind::PermissionOrLocked),
            ("powershell", "grep : The term 'grep' is not recognized as the name of a cmdlet", Some("Select-String kullan"), ToolErrorKind::CommandNotFound),
            ("powershell", "Command timed out after 30s", None, ToolErrorKind::Timeout),
            ("powershell", "error[E0425]: cannot find value `x` in this scope\nerror: could not compile `app`", None, ToolErrorKind::SyntaxOrCompile),
            ("powershell", "SyntaxError: Unexpected token '}'", None, ToolErrorKind::SyntaxOrCompile),
            ("web_fetch_content", "tcp connect error: No connection could be made because the target machine actively refused it", None, ToolErrorKind::NetworkOrConnection),
            ("call_mcp", "Invalid JSON arguments: missing field `query`", None, ToolErrorKind::JsonOrArgsInvalid),
        ];

        for (tool, err, ph, expected) in cases {
            let adv = classify_tool_error(tool, err, *ph)
                .unwrap_or_else(|| panic!("Sınıflandırılamadı: {tool} -> {err}"));
            assert_eq!(adv.kind, *expected, "Yanlış sınıf: {err}");
            assert!(!adv.hint.is_empty());
        }

        assert!(classify_tool_error("powershell", "timed out", None).unwrap().hint.contains("run_background_job"));
        assert!(!classify_tool_error("web_fetch_content", "timed out", None).unwrap().hint.contains("run_background_job"));
        let formatted = format_recovery_hint(
            "powershell",
            "grep : The term 'grep' is not recognized as the name of a cmdlet",
            Some("Select-String kullan"),
        )
        .unwrap();
        assert!(formatted.starts_with("[KURTARMA İPUCU:"));
        assert!(formatted.contains("Select-String kullan"));
    }
}
