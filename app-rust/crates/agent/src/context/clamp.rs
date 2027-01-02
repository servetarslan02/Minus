//! Bağlam sınırını aşan isteği sığdırır.

use super::*;

/// Kademe 3 — Acil Taşma Bariyeri (Hard Context Clamp):
/// Sistem öneki (`messages[0]`, varsa) ve son mesajı koruyarak bağlamı `target_tokens` altına çeker.
/// Dönen değer: `(değişiklik_sayısı, hedef_altına_indi_mi)`.
pub fn hard_clamp_context_checked(messages: &mut Vec<Value>, target_tokens: u64) -> (usize, bool) {
    let start_idx = usize::from(
        messages
            .first()
            .and_then(|m| m.get("role"))
            .and_then(|v| v.as_str())
            == Some("system"),
    );
    if target_tokens == 0 || messages.len() <= start_idx {
        let under = estimate_messages_tokens(messages) <= target_tokens;
        return (0, under);
    }
    let mut size = Size::measure(messages);
    if size.total <= target_tokens {
        return (0, true);
    }
    let mut changes = 0usize;

    // 1) Önce son 2 mesaj hariç tüm eski araç çıktılarını ve düşünme bloklarını temizle.
    // 1.5) Son 2 mesajın dışındaki kalan araç çıktılarını da baş+son korumalı micro-compact et.
    let tool_passes: [fn(&mut Vec<Value>) -> usize; 2] =
        [|m| clear_old_tool_results(m, 2, 400), |m| micro_compact_tool_results(m, 2, 600)];
    for pass in tool_passes {
        let changed = pass(messages);
        if changed > 0 {
            changes += changed;
            size = Size::measure(messages);
            if size.total <= target_tokens {
                return (changes, true);
            }
        }
    }

    // 2) Sistem mesajı (varsa index 0) ve acil bariyer notu hariç aşırı büyük metin ve multimodal array içeriklerini kırp.
    if trim_large_contents(messages, start_idx, target_tokens, &mut size, &mut changes) {
        return (changes, true);
    }

    // 3) Hâlâ tavanın üzerindeyse en eski ara mesajları düşür ve yerlerine özet koy.
    let dropped_msgs = drop_oldest_groups(messages, start_idx, target_tokens, &mut size, &mut changes);
    if !dropped_msgs.is_empty() {
        add_barrier_notice(messages, start_idx, &dropped_msgs, target_tokens, &mut size);
    }

    // 4) Son güvenlik sıkılaştırması.
    if size.total > target_tokens && squeeze_all(messages, start_idx, target_tokens, &mut size, &mut changes) {
        return (changes, true);
    }
    (changes, size.total <= target_tokens)
}

/// Mesajların tahmini boyutu; kırpma sürerken hep güncel tutulur.
struct Size {
    each: Vec<usize>,
    total: u64,
}

impl Size {
    fn measure(messages: &[Value]) -> Self {
        let each: Vec<usize> = messages
            .iter()
            .map(|m| estimate_single_message_tokens_with_image_budget(m, DEFAULT_IMAGE_TOKENS))
            .collect();
        let total = each.iter().sum::<usize>() as u64;
        Self { each, total }
    }

    fn update(&mut self, idx: usize, message: &Value) {
        let new_t = estimate_single_message_tokens_with_image_budget(message, DEFAULT_IMAGE_TOKENS);
        self.total = self.total.saturating_sub(self.each[idx] as u64).saturating_add(new_t as u64);
        self.each[idx] = new_t;
    }

    fn remove(&mut self, idx: usize) {
        let t = self.each.remove(idx);
        self.total = self.total.saturating_sub(t as u64);
    }
}

/// Bir mesajın metnini (ya da metin parçalarını) sınıra indirir. Kayda geçen tam çıktı yolu korunabilir.
fn trim_message(message: &mut Value, limit_chars: usize, keep_offload_line: bool, changes: &mut usize) -> bool {
    const OFFLOADED: &str = "[TAM ÇIKTI DOSYAYA KAYDEDİLDİ:";
    if let Some(content) = message.get("content").and_then(|v| v.as_str()) {
        if content.chars().count() <= limit_chars {
            return false;
        }
        let offloaded_line = content.lines().rev().find(|l| keep_offload_line && l.contains(OFFLOADED));
        let mut trimmed = trim_head_tail(content, limit_chars);
        if let Some(line) = offloaded_line
            && !trimmed.contains(OFFLOADED)
        {
            trimmed.push('\n');
            trimmed.push_str(line);
        }
        message["content"] = json!(trimmed);
        *changes += 1;
        return true;
    }
    let mut modified = false;
    if let Some(parts) = message.get_mut("content").and_then(|v| v.as_array_mut()) {
        for part in parts.iter_mut() {
            if let Some(txt) = part.get("text").and_then(|v| v.as_str()).map(|s| s.to_string())
                && txt.chars().count() > limit_chars
            {
                part["text"] = json!(trim_head_tail(&txt, limit_chars));
                *changes += 1;
                modified = true;
            }
        }
    }
    modified
}

/// Büyük içerikleri eskiden yeniye kırpar; hedefin altına inince `true`.
fn trim_large_contents(messages: &mut [Value], start_idx: usize, target_tokens: u64, size: &mut Size, changes: &mut usize) -> bool {
    let last_idx = messages.len().saturating_sub(1);
    for (idx, message) in messages.iter_mut().enumerate().skip(start_idx) {
        if is_barrier_notice_msg(message) {
            continue;
        }
        let limit_chars = if idx == last_idx { 3200 } else { 1400 };
        if trim_message(message, limit_chars, true, changes) {
            size.update(idx, message);
            if size.total <= target_tokens {
                return true;
            }
        }
    }
    false
}

/// Son güvenlik sıkılaştırması: bariyer notu dışındaki mesajları yeniden eskiye, giderek daha kısaya indirir.
fn squeeze_all(messages: &mut [Value], start_idx: usize, target_tokens: u64, size: &mut Size, changes: &mut usize) -> bool {
    for pass_limit in [900usize, 450, 220] {
        for idx in (start_idx..messages.len()).rev() {
            if is_barrier_notice_msg(&messages[idx]) {
                continue;
            }
            if trim_message(&mut messages[idx], pass_limit, false, changes) {
                size.update(idx, &messages[idx]);
                if size.total <= target_tokens {
                    return true;
                }
            }
        }
    }
    false
}

fn is_tool_message(messages: &[Value], idx: usize) -> bool {
    messages.get(idx).and_then(|m| m.get("role")).and_then(|v| v.as_str()) == Some("tool")
}

/// Sistem mesajı ile son iki mesajı koruyarak en eski ara mesajları düşürür.
/// OpenAI/Strata şablonları yetim `tool` mesajını HTTP 400 ile reddettiği için
/// `assistant(tool_calls)` ile ona ait araç sonuçları birlikte çıkar.
fn drop_oldest_groups(
    messages: &mut Vec<Value>,
    start_idx: usize,
    target_tokens: u64,
    size: &mut Size,
    changes: &mut usize,
) -> Vec<Value> {
    let mut dropped: Vec<Value> = Vec::new();
    let min_keep_len = start_idx + 2;
    let drop_start = if messages.get(start_idx).is_some_and(is_barrier_notice_msg) {
        start_idx + 1
    } else {
        start_idx
    };
    let mut drop_one = |messages: &mut Vec<Value>, size: &mut Size| {
        dropped.push(messages.remove(drop_start));
        size.remove(drop_start);
        *changes += 1;
    };

    // Başta kalmış yetim `tool` mesajlarını temizle
    while messages.len() > min_keep_len && is_tool_message(messages, drop_start) {
        drop_one(messages, size);
    }

    while messages.len() > min_keep_len && size.total > target_tokens && drop_start < messages.len() {
        let mut group_len = 1usize;
        while is_tool_message(messages, drop_start + group_len) {
            group_len += 1;
        }
        if messages.len().saturating_sub(group_len) < min_keep_len {
            break;
        }
        for _ in 0..group_len {
            drop_one(messages, size);
        }
    }

    // Düşürme sonrası başta yetim `tool` mesajı kalmışsa temizle
    while is_tool_message(messages, drop_start) {
        drop_one(messages, size);
    }
    dropped
}

/// Düşürülen mesajların yapılandırılmış özetini bariyer notu olarak ekler.
fn add_barrier_notice(messages: &mut Vec<Value>, start_idx: usize, dropped_msgs: &[Value], target_tokens: u64, size: &mut Size) {
    let dropped = dropped_msgs.len();
    let headroom_tok = target_tokens.saturating_sub(size.total).saturating_sub(32);
    let summary_budget = ((headroom_tok as usize) * 2).clamp(160, 2600);
    let structured_summary = crate::build_compaction_summary(dropped_msgs, summary_budget);
    let notice = format!(
        "[ACİL BAĞLAM BARİYERİ — {dropped} eski mesaj bağlamdan çıkarıldı, yapılandırılmış özet korundu]\n{structured_summary}"
    );
    prepend_notice_to_or_insert_user(messages, start_idx, &notice);
    *size = Size::measure(messages);
}

/// Kademe 3 — Acil Taşma Bariyeri (Hard Context Clamp).
pub fn hard_clamp_context(messages: &mut Vec<Value>, target_tokens: u64) -> usize {
    hard_clamp_context_checked(messages, target_tokens).0
}

/// Strata / llama.cpp / OpenAI uyumlu backend'den dönen HTTP hatasının bağlam taşması olup olmadığını tespit eder.
pub fn is_context_overflow_error(status: u16, body: &str) -> bool {
    if !matches!(status, 400 | 413 | 422 | 500) {
        return false;
    }
    let lower = body.to_ascii_lowercase();
    lower.contains("context length")
        || lower.contains("context_length_exceeded")
        || lower.contains("context window")
        || lower.contains("exceeds the available context")
        || lower.contains("maximum context")
        || lower.contains("too many tokens")
        || lower.contains("prompt is too long")
        || lower.contains("input is too long")
        || lower.contains("request too large")
        || lower.contains("token limit")
        || (lower.contains("n_ctx") && (lower.contains("exceed") || lower.contains("overflow") || lower.contains("limit")))
}
