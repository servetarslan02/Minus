//! Kullanıcının ortam değişkenleri. Windows, sonradan eklenen değişkeni açık programlara vermez; onlardan başlatılan
//! Minus da görmez. Bu yüzden süreçte bulunmayan değişken kullanıcının kayıtlı ortamından okunur.

/// Değişkenin kırpılmış değeri; yoksa ya da boşsa `None`.
pub fn user_env(name: &str) -> Option<String> {
    std::env::var(name).ok().or_else(|| saved(name)).map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

fn saved(name: &str) -> Option<String> {
    use windows::{
        core::{w, HSTRING},
        Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ},
    };
    let mut buffer = [0u16; 4096];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: `buffer` ve `size` çağrı boyunca geçerlidir; işlev `size` bayttan fazlasını yazmaz.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, w!("Environment"), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size)) }
        .ok()
        .ok()?;
    let text = buffer.get(..size as usize / 2)?;
    Some(String::from_utf16_lossy(text).trim_end_matches('\0').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_variables_are_found_without_being_inherited() {
        // Her Windows hesabının ortamında kayıtlı bir TEMP değeri vardır.
        assert!(saved("TEMP").is_some_and(|v| !v.is_empty()));
        assert!(saved("MINUS_BOYLE_BIR_DEGISKEN_YOK").is_none());
    }
}
