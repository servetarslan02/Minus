//! Tarayıcı sayfa özetindeki bağlantıları açar ve eski özetleri siler.

use super::*;

/// Playwright MCP'nin `--output-dir` ile diske yazdığı `- [Snapshot](...yml)` bağlantılarını
/// doğrudan metin olarak açar; böylece model tek çağrıda gerçek `[ref=eN]` ağacını görür.
pub(in super::super) fn expand_playwright_snapshot_links(text: &str, out_dir: &std::path::Path) -> String {
    if !text.contains("[Snapshot](") {
        return text.to_string();
    }
    let canon_out = fs::canonicalize(out_dir).ok();
    // Playwright sayfada değişenleri de yazdıysa bütün ağaç ikinci kez verilmez.
    let only_changes = text.contains("\n### Snapshot changes since ");
    const MAX_SNAPSHOT_BYTES: u64 = 2 * 1024 * 1024;
    let mut out = String::with_capacity(text.len() + 1024);
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed
            .strip_prefix("- [Snapshot](")
            .or_else(|| trimmed.strip_prefix("[Snapshot]("))
            && let Some(raw_path) = rest.strip_suffix(')')
            && let Some(ref canon_dir) = canon_out
        {
            // Playwright yolu kendi çalışma klasörüne göre yazar (`..\\..\\veri\\tarayici\\page-1.yml`). Yalnızca
            // dosya adı alınır ve hep out_dir içinden okunur; symlink ve .yml dışı dosya reddedilir.
            let raw_clean = raw_path.trim().rsplit(['/', '\\']).next().unwrap_or_default();
            let is_plain_name = !raw_clean.is_empty() && !raw_clean.contains("..") && !raw_clean.contains(':');
            let p = std::path::Path::new(raw_clean);
            let ext_ok = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| matches!(e.to_ascii_lowercase().as_str(), "yml" | "yaml"))
                .unwrap_or(false);
            if only_changes && is_plain_name && ext_ok {
                continue;
            }
            if is_plain_name
                && ext_ok
                && let Some(fname) = p.file_name()
            {
                let in_out = out_dir.join(fname);
                if let Ok(meta) = fs::symlink_metadata(&in_out)
                    && !meta.file_type().is_symlink()
                    && meta.is_file()
                    && let Ok(canon_file) = fs::canonicalize(&in_out)
                    && canon_file.starts_with(canon_dir)
                    && let Ok(f) = fs::File::open(&canon_file)
                {
                    use std::io::Read;
                    let mut buf = Vec::new();
                    if f.take(MAX_SNAPSHOT_BYTES).read_to_end(&mut buf).is_ok() {
                        let content = String::from_utf8_lossy(&buf);
                        let (shown, note) = snapshot_outline::fit_snapshot(&content, 10_000);
                        out.push_str(shown.trim_end());
                        out.push('\n');
                        if let Some(note) = note {
                            out.push_str(&note);
                            out.push('\n');
                        }
                        continue;
                    }
                }
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

pub(super) fn prune_old_playwright_snapshots(out_dir: &std::path::Path) {
    let Ok(entries) = fs::read_dir(out_dir) else {
        return;
    };
    let mut ymls: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("yml") {
                let m = e.metadata().ok()?.modified().ok()?;
                Some((m, p))
            } else {
                None
            }
        })
        .collect();
    if ymls.len() <= 25 {
        return;
    }
    ymls.sort_by_key(|(m, _)| *m);
    let drop_n = ymls.len().saturating_sub(25);
    for (_, p) in ymls.into_iter().take(drop_n) {
        let _ = fs::remove_file(p);
    }
}
