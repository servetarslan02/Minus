//! Aynı araç çağrısının döngüye girmesini yakalar.

use minus_core::tool_names as tool;
use super::*;

pub(super) const MAX_TOOL_COUNTS_ENTRIES: usize = 256;

/// Aynı araç + aynı argüman döngüsünü ve metin tekrarını algılayıp kesen koruyucu.
pub struct RepetitionGuard {
    pub(super) max_same_tool_calls: usize,
    pub(super) tool_counts: HashMap<String, usize>,
    pub(super) tool_order: VecDeque<String>,
    pub(super) last_sig: Option<String>,
    pub(super) consecutive_same: usize,
    pub(super) recent_lines: VecDeque<String>,
    pub(super) line_buf: String,
}

pub(super) fn is_stateful_observe_call(name: &str, args: &Value) -> bool {
    match name {
        tool::DESKTOP_CONTROL => {
            let sub = args.get("tool").and_then(|v| v.as_str()).unwrap_or("");
            matches!(
                sub,
                "capture_screenshot"
                    | "get_applications_and_windows_list"
                    | "get_window_tree"
                    | "validate_element"
                    | "wait_for_element"
                    | "wait_for_change"
                    | "delay"
            )
        }
        tool::BROWSER_CONTROL => {
            let sub = args.get("tool").and_then(|v| v.as_str()).unwrap_or("");
            matches!(
                sub,
                "browser_snapshot"
                    | "browser_take_screenshot"
                    | "browser_tabs"
                    | "browser_console_messages"
                    | "browser_network_requests"
                    | "browser_wait_for"
            )
        }
        tool::VIEW_BACKGROUND_JOB | tool::LIST_BACKGROUND_JOBS => true,
        _ => false,
    }
}

pub(super) fn is_write_or_edit_tool(canon: &str) -> bool {
    matches!(
        canon,
        tool::WRITE_FILE
            | tool::EDIT_FILE
            | "delete_file"
            | "move_file"
            | "copy_file"
            | "create_directory"
            | tool::POWERSHELL
            | "note_write"
            | "note_delete"
            | tool::MEMORY_ADD
            | tool::MANAGE_TODOS
    )
}

pub(super) fn is_read_only_verification_sig(sig: &str) -> bool {
    let tool = sig.split("::").next().unwrap_or("");
    matches!(
        tool,
        tool::READ_FILE
            | "view_file"
            | tool::SEARCH_FILES
            | tool::FIND_FILES
            | "grep_search"
            | "find_by_name"
            | tool::LIST_DIRECTORY
            | "list_dir"
            | "note_read"
            | tool::MEMORY_SEARCH
            | tool::FIND_TOOL
            | tool::READ_SKILL
    )
}

impl RepetitionGuard {
    pub fn new(max_same_tool_calls: usize) -> Self {
        Self {
            max_same_tool_calls: max_same_tool_calls.max(2),
            tool_counts: HashMap::new(),
            tool_order: VecDeque::with_capacity(MAX_TOOL_COUNTS_ENTRIES),
            last_sig: None,
            consecutive_same: 0,
            recent_lines: VecDeque::with_capacity(16),
            line_buf: String::new(),
        }
    }

    pub fn check_tool_call(&mut self, name: &str, args: &Value) -> Result<(), String> {
        let canon = name;
        let sig = format!("{canon}::{}", serde_json::to_string(args).unwrap_or_default());
        if self.last_sig.as_deref() == Some(sig.as_str()) {
            self.consecutive_same += 1;
        } else {
            self.last_sig = Some(sig.clone());
            self.consecutive_same = 1;
        }

        // Bir yazma/düzenleme aracı çalıştıktan sonra salt-okunur doğrulama sayaçlarını sıfırla
        // Dosya değiştiyse aynı komutu (ör. `cargo test`) yeniden çalıştırmak da meşrudur.
        if is_write_or_edit_tool(canon) {
            let edits_files = matches!(canon, tool::WRITE_FILE | tool::EDIT_FILE);
            let keep = |k: &str| {
                !is_read_only_verification_sig(k) && !(edits_files && k.starts_with("powershell::"))
            };
            self.tool_counts.retain(|k, _| keep(k));
            self.tool_order.retain(|k| keep(k));
        }

        // Ekran görüntüsü / UI ağacı / tarayıcı snapshot gibi durum gözlem çağrıları
        // araya başka bir eylem (tıklama, yazma, navigasyon) girdiğinde sıfırlanır;
        // yalnızca art arda aynı çağrı yapıldığında tekrar koruması tetiklenir.
        if is_stateful_observe_call(name, args) {
            if self.consecutive_same > self.max_same_tool_calls {
                return Err(format!(
                    "Tekrar koruması: '{name}' aracını araya başka işlem yapmadan aynı argümanlarla art arda {} kez çağırdın — tekrara girdin. Mevcut sonuçlarla ilerle veya farklı bir eylem dene.",
                    self.consecutive_same
                ));
            }
            return Ok(());
        }

        // Ekranda aynı düğmeye ya da tuşa yeniden basmak olağandır ("İleri", Tab, 1-1-1): araya başka iş girince sayı
        // sıfırlanır, yalnızca uzun ve kesintisiz bir dizi durdurulur.
        if matches!(name, tool::DESKTOP_CONTROL | tool::BROWSER_CONTROL) {
            if self.consecutive_same > self.max_same_tool_calls * 4 {
                return Err(format!(
                    "Tekrar koruması: aynı ekran işlemini art arda {} kez yaptın. Ekrana bakıp işe yarayıp yaramadığını denetle, farklı bir yol dene.",
                    self.consecutive_same
                ));
            }
            return Ok(());
        }

        if let Some(cnt) = self.tool_counts.get_mut(&sig) {
            *cnt += 1;
            let val = *cnt;
            if val > self.max_same_tool_calls {
                return Err(format!(
                    "Tekrar koruması: '{name}' aracını aynı argümanlarla {val} kez çağırdın — tekrara girdin. Aynı çağrıyı yineleme; mevcut sonuçlarla ilerle veya farklı bir yaklaşım/araç dene."
                ));
            }
            return Ok(());
        }

        while self.tool_counts.len() >= MAX_TOOL_COUNTS_ENTRIES {
            if let Some(oldest) = self.tool_order.pop_front() {
                self.tool_counts.remove(&oldest);
            } else {
                break;
            }
        }
        self.tool_order.push_back(sig.clone());
        self.tool_counts.insert(sig, 1);
        Ok(())
    }

    /// Bağlam sıkıştırılınca eski sonuçlar görünmez olur; aynı çağrıyı yinelemek yeniden meşrudur.
    pub fn reset_calls(&mut self) {
        self.tool_counts.clear();
        self.tool_order.clear();
        self.last_sig = None;
        self.consecutive_same = 0;
    }

    pub fn clear_text_lines(&mut self) {
        self.recent_lines.clear();
        self.line_buf.clear();
    }

    /// Çıktıda ardışık aynı uzun satırların (≥24 karakter) 5+ kez tekrarını yakalar;
    /// parça sınırlarında bölünen satırları `line_buf` ile birleştirir.
    pub fn check_text_loop(&mut self, text: &str) -> Result<(), String> {
        self.line_buf.push_str(text);
        while let Some(nl) = self.line_buf.find('\n') {
            let raw_line: String = self.line_buf.drain(..=nl).collect();
            let trimmed = raw_line.trim();
            if trimmed.chars().count() < 24 {
                continue;
            }
            let same = self.recent_lines.iter().filter(|l| l.as_str() == trimmed).count();
            if same >= 4 {
                return Err("Tekrar koruması: aynı ifadeyi art arda tekrarlayarak döngüye girdin. Tekrarı bırak ve farklı bir ifadeyle kaldığın yerden devam et.".into());
            }
            if self.recent_lines.len() >= 12 {
                self.recent_lines.pop_front();
            }
            self.recent_lines.push_back(trimmed.to_string());
        }
        if self.line_buf.len() > 16_384 {
            let keep_from = self.line_buf.len() - 4096;
            let boundary = (keep_from..self.line_buf.len())
                .find(|&i| self.line_buf.is_char_boundary(i))
                .unwrap_or(self.line_buf.len());
            self.line_buf.drain(..boundary);
        }
        Ok(())
    }
}
