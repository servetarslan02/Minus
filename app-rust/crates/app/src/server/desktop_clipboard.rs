//! Uzun yazıyı pano üzerinden tek seferde yapıştırır ve kişinin panosunu geri koyar. Harf harf gönderilen girdiyi yeni Not
//! Defteri gibi programlar hızlı gelince karıştırır, yavaş gelince de uzun yazı dakikalar sürer.
use std::sync::Mutex;
use std::time::Duration;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};

const TEXT: u32 = 13;
/// Yapıştıran program panoyu bu sürede okumuş olur; sonra kişinin panosu geri gelir.
const GIVE_BACK_AFTER: Duration = Duration::from_millis(1500);
/// Bundan büyük bir pano (ör. dev bir resim) saklanmaz, yazı harf harf gider.
const MOST_BYTES: usize = 64 * 1024 * 1024;

type Saved = Vec<(u32, Vec<u8>)>;

/// Geri konmayı bekleyen pano ve bizim yazdığımız hâlin sıra numarası.
static WAITING: Mutex<Option<(Saved, u32)>> = Mutex::new(None);

struct Open;

impl Open {
    fn new() -> Result<Self, String> {
        for _ in 0..20 {
            // SAFETY: açılan pano `Drop` ile kapanır.
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Ok(Self);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err("Pano başka bir program tarafından kullanılıyor.".to_string())
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: pano bu iş parçacığında açık.
        let _ = unsafe { CloseClipboard() };
    }
}

/// Bellek tutamacı olmayan biçimler (bitmap, palet, metafile); Windows bunları yanlarındaki baytlı biçimden yeniden üretir.
fn is_handle_format(format: u32) -> bool {
    matches!(format, 2 | 3 | 9 | 14 | 0x80..=0x8E | 0x200..=0x3FF)
}

fn read_all(_open: &Open) -> Result<Saved, String> {
    let (mut all, mut total, mut format) = (Saved::new(), 0, 0);
    // SAFETY: pano açık; veri pano kapanana dek geçerlidir ve hemen kopyalanır.
    unsafe {
        loop {
            format = EnumClipboardFormats(format);
            if format == 0 {
                return Ok(all);
            }
            if is_handle_format(format) {
                continue;
            }
            let Ok(data) = GetClipboardData(format) else { continue };
            let memory = HGLOBAL(data.0);
            let size = GlobalSize(memory);
            total += size;
            if total > MOST_BYTES {
                return Err("Panoda çok büyük bir içerik var.".to_string());
            }
            let start = GlobalLock(memory);
            if !start.is_null() {
                all.push((format, std::slice::from_raw_parts(start.cast::<u8>(), size).to_vec()));
                let _ = GlobalUnlock(memory);
            }
        }
    }
}

fn write_all(_open: &Open, all: &Saved) -> Result<(), String> {
    // SAFETY: pano açık; verilen belleğin sahipliği kabul edilince Windows'a geçer, edilmezse burada bırakılır.
    unsafe {
        EmptyClipboard().map_err(|e| format!("Pano boşaltılamadı: {e}"))?;
        for (format, bytes) in all {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)).map_err(|e| format!("Pano belleği ayrılamadı: {e}"))?;
            let start = GlobalLock(memory);
            if !start.is_null() {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), start.cast::<u8>(), bytes.len());
                let _ = GlobalUnlock(memory);
            }
            if let Err(e) = SetClipboardData(*format, Some(HANDLE(memory.0))) {
                let _ = GlobalFree(Some(memory));
                if *format == TEXT {
                    return Err(format!("Yazı panoya konamadı: {e}"));
                }
            }
        }
    }
    Ok(())
}

fn format_of(name: PCWSTR) -> u32 {
    // SAFETY: sabit, sıfırla biten metin.
    unsafe { RegisterClipboardFormatW(name) }
}

/// Yazıyı panoya koyar, `paste` ile yapıştırtır; kişinin panosu birazdan kendiliğinden geri gelir.
pub(super) fn paste_text(text: &str, paste: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let wide = |t: &str| t.replace("\r\n", "\n").replace('\n', "\r\n").encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let no = || 0u32.to_le_bytes().to_vec();
    let ours: Saved = vec![
        (TEXT, wide(text)),
        // Modelin yazdığı, pano geçmişinde (Win+V) ve bulut panosunda yer tutmaz.
        (format_of(w!("ExcludeClipboardContentFromMonitorProcessing")), no()),
        (format_of(w!("CanIncludeInClipboardHistory")), no()),
        (format_of(w!("CanUploadToCloudClipboard")), no()),
    ];
    let mine = {
        let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        let open = Open::new()?;
        // SAFETY: yalnızca sayı döner.
        let now = unsafe { GetClipboardSequenceNumber() };
        // Öncekini henüz geri koymadıysak panodaki bizim yazımızdır; kişinin olan, bekleyendir.
        let theirs = match waiting.take() {
            Some((saved, number)) if number == now => saved,
            _ => read_all(&open)?,
        };
        if let Err(e) = write_all(&open, &ours) {
            let _ = write_all(&open, &theirs);
            return Err(e);
        }
        drop(open);
        // SAFETY: yalnızca sayı döner.
        let mine = unsafe { GetClipboardSequenceNumber() };
        *waiting = Some((theirs, mine));
        mine
    };
    let pasted = paste();
    std::thread::spawn(move || {
        std::thread::sleep(GIVE_BACK_AFTER);
        give_back(mine);
    });
    pasted
}

/// Arada kişi ya da model panoya yeni bir şey koyduysa dokunulmaz.
fn give_back(mine: u32) {
    let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    if waiting.as_ref().is_none_or(|(_, number)| *number != mine) {
        return;
    }
    let Some((theirs, _)) = waiting.take() else { return };
    // SAFETY: yalnızca sayı döner.
    if unsafe { GetClipboardSequenceNumber() } == mine
        && let Err(e) = Open::new().and_then(|open| write_all(&open, &theirs))
    {
        eprintln!("[minus] pano geri konamadı: {e}");
    }
}
