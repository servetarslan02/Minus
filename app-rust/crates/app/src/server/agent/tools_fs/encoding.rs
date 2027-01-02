//! Dosyanın kodlamasını ve satır sonunu korur.

use super::*;

pub(super) fn normalize_eol_for_file(text: &str, use_crlf: bool) -> String {
    let lf = text.replace("\r\n", "\n");
    if use_crlf {
        lf.replace('\n', "\r\n")
    } else {
        lf
    }
}

/// Var olan dosyanın UTF-8 işaretini (BOM) ve UTF-16 kodlamasını korur: PowerShell 5 ve Excel işaretsiz UTF-8'deki
/// Türkçe harfleri bozuk okur.
pub(super) fn encode_like_existing(path: &Path, content: &str) -> Vec<u8> {
    use std::io::Read;
    let mut head = Vec::new();
    let _ = fs::File::open(path).and_then(|f| f.take(3).read_to_end(&mut head));
    if head.starts_with(&[0xFF, 0xFE]) {
        return TextEncoding::Utf16Le.encode(content.trim_start_matches('\u{feff}')).unwrap_or_default();
    }
    let bom = if head == [0xEF, 0xBB, 0xBF] && !content.starts_with('\u{feff}') { "\u{feff}" } else { "" };
    [bom.as_bytes(), content.as_bytes()].concat()
}

/// Düzenlenen dosyanın kodlaması; kaydederken aynen korunur.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in super::super) enum TextEncoding {
    Utf8,
    Utf16Le,
    Windows1254,
}

impl TextEncoding {
    pub(in super::super) fn decode(bytes: &[u8]) -> Option<(String, Self)> {
        if let Ok(s) = std::str::from_utf8(bytes) {
            return (!bytes.contains(&0)).then(|| (s.to_string(), Self::Utf8));
        }
        if let Some(body) = bytes.strip_prefix(&[0xFF, 0xFE]) {
            let (text, had_errors) = encoding_rs::UTF_16LE.decode_without_bom_handling(body);
            return (!had_errors).then(|| (text.into_owned(), Self::Utf16Le));
        }
        if bytes.contains(&0) || bytes.starts_with(&[0xFE, 0xFF]) {
            return None;
        }
        let (text, _) = encoding_rs::WINDOWS_1254.decode_without_bom_handling(bytes);
        Some((text.into_owned(), Self::Windows1254))
    }

    pub(super) fn encode(self, text: &str) -> Option<Vec<u8>> {
        match self {
            Self::Utf8 => Some(text.as_bytes().to_vec()),
            Self::Utf16Le => {
                let mut out = vec![0xFF, 0xFE];
                text.encode_utf16().for_each(|u| out.extend(u.to_le_bytes()));
                Some(out)
            }
            Self::Windows1254 => {
                let (bytes, _, unmappable) = encoding_rs::WINDOWS_1254.encode(text);
                (!unmappable).then(|| bytes.into_owned())
            }
        }
    }
}
