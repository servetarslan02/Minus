//! Bir aracın dosyalara ne yaptığını ölçer: arayüz bunu çıktı metninden tahmin etmez.
use ignore::WalkBuilder;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Üretilen ya da başkasının olan klasörler; buradaki değişiklik kullanıcının dosyası sayılmaz.
pub(crate) const SKIP_DIRS: &[&str] = &["node_modules", "target", "dist", "build", "out", ".next", ".venv", "venv", "__pycache__", "coverage"];

/// Klasördeki dosyaların boyutu ve değişme zamanı.
pub type FolderState = HashMap<PathBuf, (u64, SystemTime)>;

/// Klasör çok büyükse ya da gezmek uzun sürerse `None`: yarım liste, silinmemiş dosyayı silinmiş gösterirdi.
pub fn folder_state(root: &Path, max_files: usize, budget: Duration) -> Option<FolderState> {
    let started = Instant::now();
    let walk = WalkBuilder::new(root)
        .parents(false)
        .git_global(false)
        .require_git(false)
        .follow_links(false)
        .filter_entry(|e| e.depth() == 0 || !e.file_name().to_str().is_some_and(|n| SKIP_DIRS.contains(&n)))
        .build();
    let mut files = FolderState::new();
    for entry in walk {
        let entry = entry.ok()?;
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        if files.len() >= max_files || started.elapsed() > budget {
            return None;
        }
        // Gezerken silinen dosya yok sayılır.
        if let Ok(meta) = entry.metadata() {
            files.insert(entry.into_path(), (meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
        }
    }
    Some(files)
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum FileChange {
    Created(PathBuf),
    Modified(PathBuf),
    Deleted(PathBuf),
    Renamed { from: PathBuf, to: PathBuf },
}

/// İki durum arasındaki fark, yola göre sıralı. Taşınan dosyanın boyutu ve değişme zamanı aynı kalır.
pub fn folder_changes(before: &FolderState, after: &FolderState) -> Vec<FileChange> {
    let mut gone: Vec<&PathBuf> = before.keys().filter(|p| !after.contains_key(*p)).collect();
    gone.sort();
    let mut new: Vec<&PathBuf> = after.keys().filter(|p| !before.contains_key(*p)).collect();
    new.sort();
    let mut changes = Vec::new();
    for to in new {
        let twin = gone.iter().position(|from| before[*from] == after[to] && after[to].0 > 0);
        changes.push(match twin {
            Some(i) => FileChange::Renamed { from: gone.remove(i).clone(), to: to.clone() },
            None => FileChange::Created(to.clone()),
        });
    }
    changes.extend(gone.into_iter().map(|p| FileChange::Deleted(p.clone())));
    let mut modified: Vec<&PathBuf> = after.iter().filter(|(p, s)| before.get(*p).is_some_and(|b| b != *s)).map(|(p, _)| p).collect();
    modified.sort();
    changes.extend(modified.into_iter().map(|p| FileChange::Modified(p.clone())));
    changes
}

/// İki metin arasında eklenen ve silinen satır sayısı. Satır sonu biçimi (CRLF/LF) fark sayılmaz.
pub fn line_delta(before: &str, after: &str) -> (usize, usize) {
    let (a, b): (Vec<&str>, Vec<&str>) = (before.lines().collect(), after.lines().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let common = if a.len().saturating_mul(b.len()) <= 4_000_000 {
        let mut row = vec![0usize; b.len() + 1];
        for x in a {
            let mut diagonal = 0;
            for (j, y) in b.iter().enumerate() {
                let above = row[j + 1];
                row[j + 1] = if x == y { diagonal + 1 } else { above.max(row[j]) };
                diagonal = above;
            }
        }
        row[b.len()]
    } else {
        // Çok büyük değişiklikte sıra aranmaz, ortak satırlar sayılır.
        let mut left: HashMap<&str, usize> = HashMap::new();
        for x in a {
            *left.entry(x).or_default() += 1;
        }
        b.iter().filter(|y| left.get_mut(**y).is_some_and(|n| { let has = *n > 0; *n = n.saturating_sub(1); has })).count()
    };
    (b.len() - common, a.len() - common)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn line_delta_counts_only_real_changes() {
        assert_eq!(line_delta("a\nb\nc\n", "a\nx\nb\nc\n"), (1, 0));
        assert_eq!(line_delta("a\r\nb\r\n", "a\nb\n"), (0, 0));
        assert_eq!(line_delta("", "a\nb\n"), (2, 0));
        assert_eq!(line_delta("a\nb\nc", "c\nb\na"), (2, 2));
        assert_eq!(line_delta("a\nb\na\nb\n", "b\na\n"), (0, 2));
    }

    #[test]
    fn folder_changes_sees_create_modify_delete_and_rename() {
        let dir = std::env::temp_dir().join(format!("minus_izle_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("node_modules")).unwrap();
        for (name, text) in [("a.txt", "bir"), ("sil.txt", "gider"), ("eski ad.txt", "taşınır")] {
            fs::write(dir.join(name), text).unwrap();
        }
        let scan = || folder_state(&dir, 100, Duration::from_secs(5)).unwrap();
        let before = scan();
        fs::write(dir.join("a.txt"), "bir iki").unwrap();
        fs::write(dir.join("yeni.txt"), "yeni dosya").unwrap();
        fs::write(dir.join("node_modules/x.js"), "1").unwrap();
        fs::remove_file(dir.join("sil.txt")).unwrap();
        fs::rename(dir.join("eski ad.txt"), dir.join("İyi ad.txt")).unwrap();
        let changes = folder_changes(&before, &scan());
        assert_eq!(changes.len(), 4, "{changes:?}");
        for wanted in [
            FileChange::Created(dir.join("yeni.txt")),
            FileChange::Deleted(dir.join("sil.txt")),
            FileChange::Modified(dir.join("a.txt")),
            FileChange::Renamed { from: dir.join("eski ad.txt"), to: dir.join("İyi ad.txt") },
        ] {
            assert!(changes.contains(&wanted), "{wanted:?} yok: {changes:?}");
        }
        assert!(folder_state(&dir, 2, Duration::from_secs(5)).is_none(), "sınırı aşan klasörün listesi yarım dönmez");
        let _ = fs::remove_dir_all(&dir);
    }
}
