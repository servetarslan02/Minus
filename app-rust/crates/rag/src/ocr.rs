//! Windows yerleşik WinRT OCR (`Windows.Media.Ocr.OcrEngine`) köprüsü.
//! Taranmış belge görsellerinden (PNG/JPG/BMP/WEBP) ek ikili gerektirmeden Türkçe/İngilizce metin çıkarır.

use std::{path::Path, process::Command};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

pub fn extract_image_ocr_windows(image_path: &Path) -> Result<String, String> {
    if !image_path.is_file() {
        return Err(format!("Görsel bulunamadı: {}", image_path.display()));
    }
    let ps_path = image_path.to_string_lossy().replace('\'', "''");
    let script = format!(
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
         Add-Type -AssemblyName System.Runtime.WindowsRuntime; \
         $null = [Windows.Storage.StorageFile, Windows.Storage, ContentType=WindowsRuntime]; \
         $null = [Windows.Graphics.Imaging.BitmapDecoder, Windows.Graphics.Imaging, ContentType=WindowsRuntime]; \
         $null = [Windows.Media.Ocr.OcrEngine, Windows.Foundation, ContentType=WindowsRuntime]; \
         function Await($op, $t) {{ \
           $m = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{ $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.IsGenericMethod }} | Select-Object -First 1).MakeGenericMethod($t); \
           $task = $m.Invoke($null, @($op)); $task.Wait(); return $task.Result \
         }}; \
         $file = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync('{ps_path}')) ([Windows.Storage.StorageFile]); \
         $stream = Await ($file.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream]); \
         $dec = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder]); \
         $bmp = Await ($dec.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap]); \
         $eng = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages(); \
         if (-not $eng) {{ Write-Error 'OCR motoru baslatilamadi'; exit 2 }}; \
         $res = Await ($eng.RecognizeAsync($bmp)) ([Windows.Media.Ocr.OcrResult]); \
         Write-Output $res.Text"
    );

    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let out = cmd.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "Windows OCR hatası ({}): {}",
            image_path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        return Err(format!("OCR metin bulamadı: {}", image_path.display()));
    }
    Ok(text)
}
