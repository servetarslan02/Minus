//! Klasör ağacını listeler.

use super::*;

/// Ağaçtaki bir klasör. Gizli ve üretilmiş klasörler hiç girmez.
#[derive(Default)]
pub(super) struct TreeDir {
    pub(super) dirs: Vec<(String, TreeDir)>,
    pub(super) files: Vec<String>,
    /// Alt klasörlerdekiler dahil dosya sayısı.
    pub(super) total: usize,
}

pub(super) const TREE_MAX_LINES: usize = 400;

pub(super) const TREE_MAX_ENTRIES: usize = 20_000;

/// Klasör ağacı. Büyük klasörde baştaki dallar bütün yeri kaplamaz: her klasörün ilk dosyaları ve kalanların sayısı
/// gösterilir, yine sığmazsa derin klasörler sayıya iner.
pub(super) fn directory_tree(root: &Path, max_depth: Option<usize>) -> String {
    let mut left = TREE_MAX_ENTRIES;
    let tree = read_tree(root, 0, max_depth.unwrap_or(64).min(64), &mut left);
    if tree.dirs.is_empty() && tree.files.is_empty() {
        return "(boş klasör)".to_string();
    }
    let mut lines = Vec::new();
    for (files, depth) in [(usize::MAX, 64), (30, 64), (12, 64), (6, 64), (6, 4), (4, 3), (4, 2), (4, 1), (4, 0)] {
        lines.clear();
        render_tree(&tree, 0, files, depth, &mut lines);
        if lines.len() <= TREE_MAX_LINES {
            break;
        }
    }
    if lines.len() > TREE_MAX_LINES {
        let more = lines.len() - TREE_MAX_LINES;
        lines.truncate(TREE_MAX_LINES);
        lines.push(format!("[KESİLDİ: {more} satır daha var; daha dar bir path ver.]"));
    }
    if left == 0 {
        lines.push(format!("[Klasör çok büyük: ilk {TREE_MAX_ENTRIES} öğe sayıldı, sayılar eksik olabilir. Daha dar bir path ver.]"));
    }
    lines.join("\n")
}

pub(super) fn read_tree(dir: &Path, depth: usize, max_depth: usize, left: &mut usize) -> TreeDir {
    const SKIP_DIRS: &[&str] = &[".git", "target", "node_modules", "_arsiv", "dist", "build", ".venv", "__pycache__"];
    let mut tree = TreeDir::default();
    let Ok(entries) = fs::read_dir(dir) else { return tree };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = e.path();
        let Ok(kind) = e.file_type() else { continue };
        if *left == 0 || if kind.is_symlink() { is_protected_windows_path(&path) } else { is_protected_entry(&path) } {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        if kind.is_dir() {
            if name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            *left -= 1;
            // Gerçek klasörlerin içinde dolaşıldığı için (bağlantılar izlenmez) döngü oluşmaz.
            let sub = if depth < max_depth { read_tree(&path, depth + 1, max_depth, left) } else { TreeDir::default() };
            tree.total += sub.total;
            tree.dirs.push((name, sub));
        } else {
            *left -= 1;
            tree.total += 1;
            tree.files.push(if kind.is_symlink() { format!("{name} -> [symlink]") } else { name });
        }
    }
    tree
}

pub(super) fn render_tree(tree: &TreeDir, depth: usize, files: usize, max_depth: usize, lines: &mut Vec<String>) {
    let indent = "  ".repeat(depth);
    for (name, sub) in &tree.dirs {
        if depth < max_depth || sub.total == 0 {
            lines.push(format!("{indent}{name}/"));
            render_tree(sub, depth + 1, files, max_depth, lines);
        } else {
            lines.push(format!("{indent}{name}/ ({} dosya)", sub.total));
        }
    }
    let shown = if tree.files.len() <= files.saturating_add(1) { tree.files.len() } else { files };
    lines.extend(tree.files[..shown].iter().map(|f| format!("{indent}{f}")));
    if shown < tree.files.len() {
        lines.push(format!("{indent}… {} dosya daha", tree.files.len() - shown));
    }
}
