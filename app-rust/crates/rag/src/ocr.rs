//! Windows yerleşik WinRT OCR (`Windows.Media.Ocr.OcrEngine`) köprüsü.
//! Taranmış belge görsellerinden (PNG/JPG/BMP/WEBP) ek ikili gerektirmeden Türkçe/İngilizce metin çıkarır.

use minus_core::assign_child_to_global_job;
use std::{
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const MAX_OCR_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_OCR_STDIO_BYTES: u64 = 2 * 1024 * 1024;
const OCR_TIMEOUT_SECS: u64 = 30;

pub(crate) fn is_supported_image_magic(header: &[u8]) -> bool {
    // PNG: 89 50 4E 47 0D 0A 1A 0A
    if header.len() >= 8 && header[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A] {
        return true;
    }
    // JPEG: FF D8 FF
    if header.len() >= 3 && header[..3] == [0xFF, 0xD8, 0xFF] {
        return true;
    }
    // BMP: 42 4D
    if header.len() >= 2 && header[..2] == *b"BM" {
        return true;
    }
    // GIF: GIF87a / GIF89a
    if header.len() >= 6 && (&header[..6] == b"GIF87a" || &header[..6] == b"GIF89a") {
        return true;
    }
    // WEBP: RIFF....WEBP
    if header.len() >= 12 && &header[..4] == b"RIFF" && &header[8..12] == b"WEBP" {
        return true;
    }
    // TIFF: II*\0 or MM\0*
    if header.len() >= 4
        && (header[..4] == [b'I', b'I', 0x2A, 0x00] || header[..4] == [b'M', b'M', 0x00, 0x2A])
    {
        return true;
    }
    false
}

#[cfg(not(windows))]
pub fn extract_image_ocr_windows(_image_path: &Path) -> Result<String, String> {
    Err("Windows OCR yalnızca Windows platformunda desteklenir.".to_string())
}

#[cfg(windows)]
pub fn extract_image_ocr_windows(image_path: &Path) -> Result<String, String> {
    if !image_path.is_file() {
        return Err(format!("Görsel bulunamadı: {}", image_path.display()));
    }
    let meta = std::fs::metadata(image_path).map_err(|e| e.to_string())?;
    if meta.len() == 0 {
        return Err(format!("Görsel boş (0 bayt): {}", image_path.display()));
    }
    if meta.len() > MAX_OCR_IMAGE_BYTES {
        return Err(format!(
            "Görsel boyutu 32 MB sınırını aşıyor ({} bayt): {}",
            meta.len(),
            image_path.display()
        ));
    }
    // Geçersiz/metin dosyaları için gereksiz PowerShell WinRT süreci başlatma
    {
        use std::io::Read;
        let mut f = std::fs::File::open(image_path).map_err(|e| e.to_string())?;
        let mut header = [0u8; 16];
        let n = f.read(&mut header).map_err(|e| e.to_string())?;
        if !is_supported_image_magic(&header[..n]) {
            return Err(format!(
                "Desteklenmeyen görsel biçimi (PNG/JPG/BMP/WEBP/GIF/TIFF bekleniyor): {}",
                image_path.display()
            ));
        }
    }
    // WinRT StorageFile::GetFileFromPathAsync mutlak yol gerektirir; \\?\ önekini temizle.
    let canon = std::fs::canonicalize(image_path).map_err(|e| e.to_string())?;
    let canon_str = canon.to_string_lossy();
    let winrt_path = canon_str.strip_prefix(r"\\?\").unwrap_or(&canon_str);

    // Dosya yolunu script metnine gömmek yerine ortam değişkeninden al (PowerShell enjeksiyon koruması).
    let script = "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
         Add-Type -AssemblyName System.Runtime.WindowsRuntime; \
         $null = [Windows.Storage.StorageFile, Windows.Storage, ContentType=WindowsRuntime]; \
         $null = [Windows.Graphics.Imaging.BitmapDecoder, Windows.Graphics.Imaging, ContentType=WindowsRuntime]; \
         $null = [Windows.Media.Ocr.OcrEngine, Windows.Foundation, ContentType=WindowsRuntime]; \
         function Await($op, $t) { \
           $m = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.IsGenericMethod } | Select-Object -First 1).MakeGenericMethod($t); \
           $task = $m.Invoke($null, @($op)); $task.Wait(); return $task.Result \
         }; \
         $file = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync($env:MINUS_OCR_PATH)) ([Windows.Storage.StorageFile]); \
         $stream = Await ($file.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream]); \
         $dec = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder]); \
         $bmp = Await ($dec.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap]); \
         $eng = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages(); \
         if (-not $eng) { Write-Error 'OCR motoru baslatilamadi'; exit 2 }; \
         $res = Await ($eng.RecognizeAsync($bmp)) ([Windows.Media.Ocr.OcrResult]); \
         Write-Output $res.Text";

    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("MINUS_OCR_PATH", winrt_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let _ = assign_child_to_global_job(&child);
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let out_t = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        if let Some(r) = stdout_pipe {
            let _ = r.take(MAX_OCR_STDIO_BYTES).read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    });
    let err_t = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        if let Some(r) = stderr_pipe {
            let _ = r.take(MAX_OCR_STDIO_BYTES).read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    });
    let deadline = Instant::now() + Duration::from_secs(OCR_TIMEOUT_SECS);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_t.join();
                    let _ = err_t.join();
                    return Err(format!("Windows OCR {OCR_TIMEOUT_SECS} sn zaman aşımına uğradı"));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_t.join();
                let _ = err_t.join();
                return Err(e.to_string());
            }
        }
    };
    let stdout = out_t.join().unwrap_or_default();
    let stderr = err_t.join().unwrap_or_default();
    if !status.success() {
        return Err(format!(
            "Windows OCR hatası ({}): {}",
            image_path.display(),
            stderr.trim()
        ));
    }
    let text = stdout.trim().to_string();
    if text.is_empty() {
        return Err(format!("OCR metin bulamadı: {}", image_path.display()));
    }
    Ok(text)
}

#[cfg(test)]
mod p15_ocr_tests {
    use super::*;

    #[test]
    fn p15_07_ocr_magic_bytes_rejects_text_and_accepts_known_formats() {
        assert!(is_supported_image_magic(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));
        assert!(is_supported_image_magic(&[0xFF, 0xD8, 0xFF, 0xE0]));
        assert!(is_supported_image_magic(b"BM\x00\x00"));
        assert!(is_supported_image_magic(b"RIFF\x12\x34\x56\x78WEBP"));
        assert!(is_supported_image_magic(b"GIF89a"));
        assert!(!is_supported_image_magic(b"hello plain text"));
        assert!(!is_supported_image_magic(b""));

        let tmp = std::env::temp_dir().join(format!("minus_p15_ocr_{}.txt", std::process::id()));
        std::fs::write(&tmp, b"not an image file").unwrap();
        let err = extract_image_ocr_windows(&tmp).expect_err("Metin dosyası OCR öncesi reddedilmeli");
        assert!(err.contains("Desteklenmeyen görsel biçimi") || err.contains("Windows platformunda"), "err={err}");
        let _ = std::fs::remove_file(&tmp);
    }
}
