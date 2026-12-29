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
const OCR_TIMEOUT_SECS: u64 = 30;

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
        .env("MINUS_OCR_PATH", image_path)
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
        let mut buf = Vec::new();
        if let Some(mut r) = stdout_pipe {
            let _ = std::io::Read::read_to_end(&mut r, &mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    });
    let err_t = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stderr_pipe {
            let _ = std::io::Read::read_to_end(&mut r, &mut buf);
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
                    return Err(format!("Windows OCR {OCR_TIMEOUT_SECS} sn zaman aşımına uğradı"));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(e.to_string()),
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
