use ignore::WalkBuilder;
use minus_memory::normalize_tr_lower;
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock, RwLock,
    },
    time::SystemTime,
};
use tree_sitter::{Language, Node, Parser};

const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_CACHE_ENTRIES: usize = 4096;
const SKIP_DIRS: &[&str] = &[".git", "node_modules", "target", "dist", "ui-dist"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SymbolKind {
    Fn,
    Method,
    Struct,
    Class,
    Enum,
    Trait,
    Interface,
    Type,
    Const,
}

impl SymbolKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fn => "fn",
            Self::Method => "method",
            Self::Struct => "struct",
            Self::Class => "class",
            Self::Enum => "enum",
            Self::Trait => "trait",
            Self::Interface => "interface",
            Self::Type => "type",
            Self::Const => "const",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    pub file: PathBuf,
    pub line: usize,
    pub end_line: usize,
    pub parent: Option<String>,
    pub signature: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Reference {
    pub file: PathBuf,
    pub line: usize,
    pub column: usize,
    pub is_definition: bool,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lang {
    Rust,
    Python,
    JavaScript,
    TypeScript,
    Tsx,
    CSharp,
    Go,
}

impl Lang {
    fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "rs" => Some(Self::Rust),
            "py" | "pyi" => Some(Self::Python),
            "js" | "mjs" | "cjs" | "jsx" => Some(Self::JavaScript),
            "ts" | "mts" | "cts" => Some(Self::TypeScript),
            "tsx" => Some(Self::Tsx),
            "cs" => Some(Self::CSharp),
            "go" => Some(Self::Go),
            _ => None,
        }
    }

    fn ts_language(self) -> Language {
        match self {
            Self::Rust => tree_sitter_rust::LANGUAGE.into(),
            Self::Python => tree_sitter_python::LANGUAGE.into(),
            Self::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            Self::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Self::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Self::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
            Self::Go => tree_sitter_go::LANGUAGE.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    modified: Option<SystemTime>,
    size: u64,
}

#[derive(Clone)]
struct IndexedSymbol {
    symbol: Symbol,
    name_lower: String,
}

#[derive(Clone)]
struct CachedFile {
    stamp: FileStamp,
    last_used: u64,
    entries: Arc<Vec<IndexedSymbol>>,
}

static SYMBOL_CACHE: OnceLock<RwLock<HashMap<PathBuf, CachedFile>>> = OnceLock::new();
static CACHE_CLOCK: AtomicU64 = AtomicU64::new(0);

fn cache_store() -> &'static RwLock<HashMap<PathBuf, CachedFile>> {
    SYMBOL_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn next_tick() -> u64 {
    CACHE_CLOCK.fetch_add(1, Ordering::Relaxed) + 1
}

fn file_stamp(path: &Path) -> Result<(FileStamp, bool), String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("Dosya bilgisi okunamadı ({}): {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Ok((FileStamp { modified: None, size: 0 }, true));
    }
    if !meta.is_file() {
        return Err(format!("Yol normal bir dosya değil: {}", path.display()));
    }
    Ok((
        FileStamp {
            modified: meta.modified().ok(),
            size: meta.len(),
        },
        false,
    ))
}

fn get_cached_entries(path: &Path, stamp: FileStamp) -> Option<Arc<Vec<IndexedSymbol>>> {
    let guard = cache_store().read().ok()?;
    let entry = guard.get(path)?;
    if entry.stamp == stamp {
        Some(Arc::clone(&entry.entries))
    } else {
        None
    }
}

fn to_indexed(symbols: Vec<Symbol>) -> Arc<Vec<IndexedSymbol>> {
    Arc::new(
        symbols
            .into_iter()
            .map(|symbol| {
                let name_lower = normalize_tr_lower(&symbol.name);
                IndexedSymbol { symbol, name_lower }
            })
            .collect(),
    )
}

fn put_cached_batch(items: Vec<(PathBuf, FileStamp, Arc<Vec<IndexedSymbol>>)>) {
    if items.is_empty() {
        return;
    }
    let Ok(mut guard) = cache_store().write() else {
        return;
    };
    for (path, stamp, entries) in items {
        let tick = next_tick();
        if !guard.contains_key(&path) && guard.len() >= MAX_CACHE_ENTRIES {
            // Üst sınır aşılınca en eski kullanılanların çeyreğini boşalt.
            let mut order: Vec<(u64, PathBuf)> = guard
                .iter()
                .map(|(k, v)| (v.last_used, k.clone()))
                .collect();
            order.sort_by_key(|(used, _)| *used);
            let drop_count = (MAX_CACHE_ENTRIES / 4).max(1);
            for (_, k) in order.into_iter().take(drop_count) {
                guard.remove(&k);
            }
        }
        guard.insert(
            path,
            CachedFile {
                stamp,
                last_used: tick,
                entries,
            },
        );
    }
}

fn parse_file_symbols(path: &Path, lang: Lang, source: &str) -> Result<Vec<Symbol>, String> {
    let mut parser = Parser::new();
    parser
        .set_language(&lang.ts_language())
        .map_err(|e| format!("Dil yüklenemedi: {e}"))?;
    let Some(tree) = parser.parse(source, None) else {
        return Err(format!("Dosya ayrıştırılamadı: {}", path.display()));
    };
    let mut out = Vec::new();
    let mut ctx = ExtractCtx {
        path,
        lang,
        source: source.as_bytes(),
        out: &mut out,
    };
    walk_symbols(tree.root_node(), None, &mut ctx);
    out.sort_by_key(|s| (s.line, s.end_line));
    Ok(out)
}

struct ExtractCtx<'a> {
    path: &'a Path,
    lang: Lang,
    source: &'a [u8],
    out: &'a mut Vec<Symbol>,
}

fn node_text<'a>(node: Node<'a>, source: &'a [u8]) -> &'a str {
    node.utf8_text(source).unwrap_or("")
}

fn collapse_whitespace(raw: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(max_chars + 4));
    let mut prev_ws = false;
    let mut count = 0usize;
    for ch in raw.trim().chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                count += 1;
                prev_ws = true;
            }
        } else {
            out.push(ch);
            count += 1;
            prev_ws = false;
        }
        if count >= max_chars {
            out.push('…');
            break;
        }
    }
    out.trim().to_string()
}

fn make_signature(node: Node<'_>, source: &[u8]) -> String {
    let start = node.start_byte();
    let end = node
        .child_by_field_name("body")
        .map(|b| b.start_byte())
        .unwrap_or_else(|| node.end_byte());
    let slice = source
        .get(start..end.max(start))
        .and_then(|b| std::str::from_utf8(b).ok())
        .unwrap_or("");
    let cleaned = slice.trim_end().trim_end_matches('{').trim_end();
    collapse_whitespace(cleaned, 140)
}

fn push_symbol(
    ctx: &mut ExtractCtx<'_>,
    node: Node<'_>,
    name: &str,
    kind: SymbolKind,
    parent: Option<&str>,
) {
    let clean = name.trim();
    if clean.is_empty() {
        return;
    }
    ctx.out.push(Symbol {
        name: clean.to_string(),
        kind,
        file: ctx.path.to_path_buf(),
        line: node.start_position().row + 1,
        end_line: node.end_position().row + 1,
        parent: parent.map(|s| s.to_string()),
        signature: make_signature(node, ctx.source),
    });
}

fn walk_symbols(node: Node<'_>, parent: Option<&str>, ctx: &mut ExtractCtx<'_>) {
    match ctx.lang {
        Lang::Rust => walk_rust(node, parent, ctx),
        Lang::Python => walk_python(node, parent, ctx),
        Lang::JavaScript | Lang::TypeScript | Lang::Tsx => walk_js_ts(node, parent, ctx),
        Lang::CSharp => walk_csharp(node, parent, ctx),
        Lang::Go => walk_go(node, parent, ctx),
    }
}

fn rust_impl_target_name(node: Node<'_>, source: &[u8]) -> Option<String> {
    let ty = node.child_by_field_name("type")?;
    let raw = node_text(ty, source).trim();
    if raw.is_empty() {
        return None;
    }
    // `Foo<T>` -> `Foo`, `a::b::Foo<T>` -> `Foo`
    let before_gen = raw.split('<').next().unwrap_or(raw).trim();
    let short = before_gen.rsplit("::").next().unwrap_or(before_gen).trim();
    if short.is_empty() {
        None
    } else {
        Some(short.to_string())
    }
}

fn walk_rust(node: Node<'_>, parent: Option<&str>, ctx: &mut ExtractCtx<'_>) {
    let kind = node.kind();
    let mut next_parent: Option<String> = None;

    match kind {
        "function_item" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let sym_kind = if parent.is_some() {
                    SymbolKind::Method
                } else {
                    SymbolKind::Fn
                };
                push_symbol(ctx, node, node_text(name_node, ctx.source), sym_kind, parent);
            }
            return;
        }
        "function_signature_item" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                push_symbol(
                    ctx,
                    node,
                    node_text(name_node, ctx.source),
                    SymbolKind::Method,
                    parent,
                );
            }
            return;
        }
        "struct_item" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                push_symbol(
                    ctx,
                    node,
                    node_text(name_node, ctx.source),
                    SymbolKind::Struct,
                    parent,
                );
            }
            return;
        }
        "enum_item" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                push_symbol(
                    ctx,
                    node,
                    node_text(name_node, ctx.source),
                    SymbolKind::Enum,
                    parent,
                );
            }
            return;
        }
        "trait_item" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let name = node_text(name_node, ctx.source).to_string();
                push_symbol(ctx, node, &name, SymbolKind::Trait, parent);
                next_parent = Some(name);
            }
        }
        "type_item" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                push_symbol(
                    ctx,
                    node,
                    node_text(name_node, ctx.source),
                    SymbolKind::Type,
                    parent,
                );
            }
            return;
        }
        "const_item" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                push_symbol(
                    ctx,
                    node,
                    node_text(name_node, ctx.source),
                    SymbolKind::Const,
                    parent,
                );
            }
            return;
        }
        "impl_item" => {
            next_parent = rust_impl_target_name(node, ctx.source);
        }
        _ => {}
    }

    let child_parent = next_parent.as_deref().or(parent);
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_rust(child, child_parent, ctx);
    }
}

fn is_python_const_name(name: &str) -> bool {
    name.len() >= 2
        && name.chars().any(|c| c.is_ascii_uppercase())
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

fn walk_python(node: Node<'_>, parent: Option<&str>, ctx: &mut ExtractCtx<'_>) {
    let mut next_parent: Option<String> = None;
    match node.kind() {
        "class_definition" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let name = node_text(name_node, ctx.source).to_string();
                push_symbol(ctx, node, &name, SymbolKind::Class, parent);
                next_parent = Some(name);
            }
        }
        "function_definition" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let sym_kind = if parent.is_some() {
                    SymbolKind::Method
                } else {
                    SymbolKind::Fn
                };
                push_symbol(ctx, node, node_text(name_node, ctx.source), sym_kind, parent);
            }
            return;
        }
        "assignment" if parent.is_none() => {
            if let Some(left) = node.child_by_field_name("left")
                && left.kind() == "identifier"
            {
                let name = node_text(left, ctx.source);
                if is_python_const_name(name) {
                    push_symbol(ctx, node, name, SymbolKind::Const, None);
                }
            }
        }
        _ => {}
    }

    let child_parent = next_parent.as_deref().or(parent);
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_python(child, child_parent, ctx);
    }
}

fn is_js_function_value(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "arrow_function" | "function_expression" | "function" | "generator_function"
    )
}

fn is_const_lexical(node: Node<'_>, source: &[u8]) -> bool {
    node.kind() == "lexical_declaration" && node_text(node, source).trim_start().starts_with("const")
}

fn walk_js_ts(node: Node<'_>, parent: Option<&str>, ctx: &mut ExtractCtx<'_>) {
    let mut next_parent: Option<String> = None;

    match node.kind() {
        "function_declaration" | "generator_function_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                push_symbol(
                    ctx,
                    node,
                    node_text(name_node, ctx.source),
                    SymbolKind::Fn,
                    parent,
                );
            }
        }
        "class_declaration" | "abstract_class_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let name = node_text(name_node, ctx.source).to_string();
                push_symbol(ctx, node, &name, SymbolKind::Class, parent);
                next_parent = Some(name);
            }
        }
        "method_definition" | "method_signature" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                push_symbol(
                    ctx,
                    node,
                    node_text(name_node, ctx.source),
                    SymbolKind::Method,
                    parent,
                );
            }
        }
        "public_field_definition" => {
            if let Some(name_node) = node.child_by_field_name("name")
                && let Some(val) = node.child_by_field_name("value")
                && is_js_function_value(val)
            {
                push_symbol(
                    ctx,
                    node,
                    node_text(name_node, ctx.source),
                    SymbolKind::Method,
                    parent,
                );
            }
        }
        "interface_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let name = node_text(name_node, ctx.source).to_string();
                push_symbol(ctx, node, &name, SymbolKind::Interface, parent);
                next_parent = Some(name);
            }
        }
        "type_alias_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                push_symbol(
                    ctx,
                    node,
                    node_text(name_node, ctx.source),
                    SymbolKind::Type,
                    parent,
                );
            }
        }
        "enum_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                push_symbol(
                    ctx,
                    node,
                    node_text(name_node, ctx.source),
                    SymbolKind::Enum,
                    parent,
                );
            }
        }
        "variable_declarator" => {
            if let Some(name_node) = node.child_by_field_name("name")
                && name_node.kind() == "identifier"
            {
                let decl_parent = node.parent();
                let is_const = decl_parent.is_some_and(|p| is_const_lexical(p, ctx.source));
                let is_top_level = decl_parent
                    .and_then(|p| p.parent())
                    .is_some_and(|gp| matches!(gp.kind(), "program" | "export_statement"));
                let is_fn = node
                    .child_by_field_name("value")
                    .is_some_and(is_js_function_value);
                if is_fn {
                    push_symbol(
                        ctx,
                        node,
                        node_text(name_node, ctx.source),
                        SymbolKind::Fn,
                        parent,
                    );
                } else if is_const && is_top_level {
                    push_symbol(
                        ctx,
                        node,
                        node_text(name_node, ctx.source),
                        SymbolKind::Const,
                        parent,
                    );
                }
            }
        }
        _ => {}
    }

    let child_parent = next_parent.as_deref().or(parent);
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_js_ts(child, child_parent, ctx);
    }
}

fn walk_csharp(node: Node<'_>, parent: Option<&str>, ctx: &mut ExtractCtx<'_>) {
    let mut next_parent: Option<String> = None;

    match node.kind() {
        "class_declaration" | "record_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let name = node_text(name_node, ctx.source).to_string();
                push_symbol(ctx, node, &name, SymbolKind::Class, parent);
                next_parent = Some(name);
            }
        }
        "struct_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let name = node_text(name_node, ctx.source).to_string();
                push_symbol(ctx, node, &name, SymbolKind::Struct, parent);
                next_parent = Some(name);
            }
        }
        "interface_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let name = node_text(name_node, ctx.source).to_string();
                push_symbol(ctx, node, &name, SymbolKind::Interface, parent);
                next_parent = Some(name);
            }
        }
        "enum_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                push_symbol(
                    ctx,
                    node,
                    node_text(name_node, ctx.source),
                    SymbolKind::Enum,
                    parent,
                );
            }
        }
        "method_declaration" | "constructor_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                push_symbol(
                    ctx,
                    node,
                    node_text(name_node, ctx.source),
                    SymbolKind::Method,
                    parent,
                );
            }
        }
        "delegate_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                push_symbol(
                    ctx,
                    node,
                    node_text(name_node, ctx.source),
                    SymbolKind::Type,
                    parent,
                );
            }
        }
        "field_declaration" => {
            let mut has_const = false;
            let mut cursor = node.walk();
            for ch in node.children(&mut cursor) {
                if ch.kind() == "modifier" && node_text(ch, ctx.source) == "const" {
                    has_const = true;
                    break;
                }
            }
            if has_const {
                let mut c2 = node.walk();
                for ch in node.children(&mut c2) {
                    if ch.kind() == "variable_declaration" {
                        let mut c3 = ch.walk();
                        for decl in ch.children(&mut c3) {
                            if decl.kind() == "variable_declarator"
                                && let Some(name_node) = decl.child_by_field_name("name")
                            {
                                push_symbol(
                                    ctx,
                                    node,
                                    node_text(name_node, ctx.source),
                                    SymbolKind::Const,
                                    parent,
                                );
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }

    let child_parent = next_parent.as_deref().or(parent);
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_csharp(child, child_parent, ctx);
    }
}

fn go_receiver_type_name(node: Node<'_>, source: &[u8]) -> Option<String> {
    let recv = node.child_by_field_name("receiver")?;
    let mut stack = vec![recv];
    while let Some(cur) = stack.pop() {
        if cur.kind() == "type_identifier" {
            let name = node_text(cur, source).trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
        let mut c = cur.walk();
        for ch in cur.children(&mut c) {
            stack.push(ch);
        }
    }
    None
}

fn walk_go(node: Node<'_>, parent: Option<&str>, ctx: &mut ExtractCtx<'_>) {
    match node.kind() {
        "function_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                push_symbol(
                    ctx,
                    node,
                    node_text(name_node, ctx.source),
                    SymbolKind::Fn,
                    parent,
                );
            }
        }
        "method_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let recv = go_receiver_type_name(node, ctx.source);
                push_symbol(
                    ctx,
                    node,
                    node_text(name_node, ctx.source),
                    SymbolKind::Method,
                    recv.as_deref().or(parent),
                );
            }
        }
        "type_spec" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                let sym_kind = match node.child_by_field_name("type").map(|t| t.kind()) {
                    Some("struct_type") => SymbolKind::Struct,
                    Some("interface_type") => SymbolKind::Interface,
                    _ => SymbolKind::Type,
                };
                push_symbol(ctx, node, node_text(name_node, ctx.source), sym_kind, parent);
            }
        }
        "const_spec" => {
            if let Some(name_node) = node.child_by_field_name("name") {
                push_symbol(
                    ctx,
                    node,
                    node_text(name_node, ctx.source),
                    SymbolKind::Const,
                    parent,
                );
            }
        }
        _ => {}
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_go(child, parent, ctx);
    }
}

/// Tek bir dosyadaki sembollerin sıralı listesini döner.
pub fn outline(file: &Path) -> Result<Vec<Symbol>, String> {
    if !file.exists() {
        return Err(format!("Dosya bulunamadı: {}", file.display()));
    }
    let Some(lang) = Lang::from_path(file) else {
        return Err(format!(
            "Desteklenmeyen dosya uzantısı: {}",
            file.display()
        ));
    };
    let (stamp, is_symlink) = file_stamp(file)?;
    if is_symlink {
        return Err(format!("Sembolik bağ desteklenmiyor: {}", file.display()));
    }
    if stamp.size > MAX_FILE_BYTES {
        return Err(format!(
            "Dosya 2 MB boyut sınırını aşıyor: {}",
            file.display()
        ));
    }
    if let Some(cached) = get_cached_entries(file, stamp) {
        return Ok(cached.iter().map(|e| e.symbol.clone()).collect());
    }
    let content = fs::read_to_string(file)
        .map_err(|e| format!("Dosya okunamadı ({}): {e}", file.display()))?;
    let symbols = parse_file_symbols(file, lang, &content)?;
    let indexed = to_indexed(symbols.clone());
    put_cached_batch(vec![(file.to_path_buf(), stamp, indexed)]);
    Ok(symbols)
}

fn should_skip_dir(name: &str) -> bool {
    SKIP_DIRS.iter().any(|s| s.eq_ignore_ascii_case(name))
}

fn build_walker(root: &Path) -> WalkBuilder {
    let mut wb = WalkBuilder::new(root);
    wb.hidden(false)
        .follow_links(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(true)
        .require_git(false)
        .filter_entry(|entry| {
            if entry.depth() == 0 {
                return true;
            }
            if entry.file_type().is_some_and(|ft| ft.is_symlink()) {
                return false;
            }
            if entry.file_type().is_some_and(|ft| ft.is_dir()) {
                let name = entry.file_name().to_string_lossy();
                if should_skip_dir(&name) {
                    return false;
                }
            }
            true
        });
    wb
}

fn visit_indexed_files<F>(root: &Path, on_file: F) -> Result<(), String>
where
    F: Fn(&[IndexedSymbol]) + Sync,
{
    if !root.exists() {
        return Err(format!("Yol bulunamadı: {}", root.display()));
    }
    if root.is_file() {
        let syms = outline(root)?;
        let indexed = to_indexed(syms);
        on_file(&indexed);
        return Ok(());
    }
    if !root.is_dir() {
        return Err(format!("Geçersiz yol: {}", root.display()));
    }

    let new_cache_entries: Mutex<Vec<(PathBuf, FileStamp, Arc<Vec<IndexedSymbol>>)>> =
        Mutex::new(Vec::new());

    build_walker(root).build_parallel().run(|| {
        let new_cache_entries = &new_cache_entries;
        let on_file = &on_file;
        Box::new(move |entry_res| {
            let Ok(entry) = entry_res else {
                return ignore::WalkState::Continue;
            };
            if !entry.file_type().is_some_and(|ft| ft.is_file()) {
                return ignore::WalkState::Continue;
            }
            let path = entry.path();
            let Some(lang) = Lang::from_path(path) else {
                return ignore::WalkState::Continue;
            };
            let Ok((stamp, is_symlink)) = file_stamp(path) else {
                return ignore::WalkState::Continue;
            };
            if is_symlink || stamp.size > MAX_FILE_BYTES {
                return ignore::WalkState::Continue;
            }
            if let Some(cached) = get_cached_entries(path, stamp) {
                if !cached.is_empty() {
                    on_file(&cached);
                }
                return ignore::WalkState::Continue;
            }
            let Ok(content) = fs::read_to_string(path) else {
                return ignore::WalkState::Continue;
            };
            let Ok(syms) = parse_file_symbols(path, lang, &content) else {
                return ignore::WalkState::Continue;
            };
            let indexed = to_indexed(syms);
            if !indexed.is_empty() {
                on_file(&indexed);
            }
            if let Ok(mut cg) = new_cache_entries.lock() {
                cg.push((path.to_path_buf(), stamp, indexed));
            }
            ignore::WalkState::Continue
        })
    });

    if let Ok(mut cg) = new_cache_entries.lock() {
        let batch = std::mem::take(&mut *cg);
        put_cached_batch(batch);
    }
    Ok(())
}

/// Kök altındaki tüm desteklenen dosyaların sembollerini paralel ve önbellekli olarak toplar.
pub fn list_all_symbols(root: &Path) -> Result<Vec<Symbol>, String> {
    let collected: Mutex<Vec<Symbol>> = Mutex::new(Vec::new());
    visit_indexed_files(root, |entries| {
        if let Ok(mut g) = collected.lock() {
            g.extend(entries.iter().map(|e| e.symbol.clone()));
        }
    })?;
    let mut all = collected.into_inner().unwrap_or_else(|e| e.into_inner());
    all.sort_by(|a, b| a.file.cmp(&b.file).then(a.line.cmp(&b.line)));
    Ok(all)
}

/// Kök altında ada göre sembol arar: tam ad önce, sonra ad başı, sonra içinde geçen (büyük/küçük harf duyarsız).
pub fn find_symbol(root: &Path, name: &str) -> Result<Vec<Symbol>, String> {
    let query = normalize_tr_lower(name.trim());
    if query.is_empty() {
        return Err("Aranacak sembol adı boş olamaz.".to_string());
    }
    let ranked: Mutex<Vec<(u8, Symbol)>> = Mutex::new(Vec::new());
    visit_indexed_files(root, |entries| {
        let mut local: Vec<(u8, Symbol)> = Vec::new();
        for entry in entries {
            let tier = if entry.name_lower == query {
                0
            } else if entry.name_lower.starts_with(&query) {
                1
            } else if entry.name_lower.contains(&query) {
                2
            } else {
                continue;
            };
            local.push((tier, entry.symbol.clone()));
        }
        if !local.is_empty()
            && let Ok(mut g) = ranked.lock()
        {
            g.extend(local);
        }
    })?;
    let mut ranked = ranked.into_inner().unwrap_or_else(|e| e.into_inner());
    ranked.sort_by(|(ta, a), (tb, b)| {
        ta.cmp(tb)
            .then_with(|| a.name.len().cmp(&b.name.len()))
            .then_with(|| a.file.cmp(&b.file))
            .then_with(|| a.line.cmp(&b.line))
    });
    Ok(ranked.into_iter().map(|(_, s)| s).collect())
}

fn is_comment_or_pure_string(kind: &str) -> bool {
    matches!(
        kind,
        "comment"
            | "line_comment"
            | "block_comment"
            | "string_literal"
            | "raw_string_literal"
            | "char_literal"
            | "byte_string_literal"
            | "byte_literal"
            | "string_content"
            | "string_fragment"
            | "interpreted_string_literal"
            | "rune_literal"
            | "verbatim_string_literal"
            | "character_literal"
            | "interpolated_string_text"
    )
}

fn is_interpolated_string(kind: &str) -> bool {
    matches!(
        kind,
        "string" | "template_string" | "interpolated_string_expression"
    )
}

fn is_identifier_kind(kind: &str) -> bool {
    matches!(
        kind,
        "identifier"
            | "type_identifier"
            | "field_identifier"
            | "property_identifier"
            | "shorthand_field_identifier"
    )
}

fn is_definition_node(node: Node<'_>, lang: Lang) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    let pkind = parent.kind();
    if let Some(name_child) = parent.child_by_field_name("name")
        && name_child.id() == node.id()
    {
        return match lang {
            Lang::Rust => matches!(
                pkind,
                "function_item"
                    | "function_signature_item"
                    | "struct_item"
                    | "enum_item"
                    | "trait_item"
                    | "type_item"
                    | "const_item"
            ),
            Lang::Python => matches!(pkind, "function_definition" | "class_definition"),
            Lang::JavaScript | Lang::TypeScript | Lang::Tsx => matches!(
                pkind,
                "function_declaration"
                    | "generator_function_declaration"
                    | "class_declaration"
                    | "abstract_class_declaration"
                    | "method_definition"
                    | "method_signature"
                    | "public_field_definition"
                    | "interface_declaration"
                    | "type_alias_declaration"
                    | "enum_declaration"
                    | "variable_declarator"
            ),
            Lang::CSharp => matches!(
                pkind,
                "class_declaration"
                    | "record_declaration"
                    | "struct_declaration"
                    | "interface_declaration"
                    | "enum_declaration"
                    | "method_declaration"
                    | "constructor_declaration"
                    | "delegate_declaration"
                    | "variable_declarator"
            ),
            Lang::Go => matches!(
                pkind,
                "function_declaration" | "method_declaration" | "type_spec" | "const_spec"
            ),
        };
    }
    if lang == Lang::Python
        && pkind == "assignment"
        && parent.child_by_field_name("left").is_some_and(|l| l.id() == node.id())
    {
        return true;
    }
    false
}

fn collect_refs_in_node(
    node: Node<'_>,
    lang: Lang,
    source: &[u8],
    lines: &[&str],
    target_lower: &str,
    file: &Path,
    out: &mut Vec<Reference>,
) {
    let kind = node.kind();
    if is_comment_or_pure_string(kind) {
        return;
    }
    if is_interpolated_string(kind) {
        // Şablon/f-string içinde yalnızca kod yerleştirme bloklarına in.
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            if matches!(child.kind(), "template_substitution" | "interpolation") {
                collect_refs_in_node(child, lang, source, lines, target_lower, file, out);
            }
        }
        return;
    }
    if node.child_count() == 0 && is_identifier_kind(kind) {
        let text = node_text(node, source);
        if normalize_tr_lower(text) == target_lower {
            let pos = node.start_position();
            let line_text = lines.get(pos.row).copied().unwrap_or("").trim();
            out.push(Reference {
                file: file.to_path_buf(),
                line: pos.row + 1,
                column: pos.column + 1,
                is_definition: is_definition_node(node, lang),
                text: collapse_whitespace(line_text, 140),
            });
        }
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_refs_in_node(child, lang, source, lines, target_lower, file, out);
    }
}

fn scan_file_references(
    path: &Path,
    lang: Lang,
    target_lower: &str,
) -> Result<Vec<Reference>, String> {
    let content = fs::read_to_string(path)
        .map_err(|e| format!("Dosya okunamadı ({}): {e}", path.display()))?;
    // Ham metinde hiç geçmiyorsa AST ayrıştırmasını atla.
    if !normalize_tr_lower(&content).contains(target_lower) {
        return Ok(Vec::new());
    }
    let mut parser = Parser::new();
    parser
        .set_language(&lang.ts_language())
        .map_err(|e| format!("Dil yüklenemedi: {e}"))?;
    let Some(tree) = parser.parse(&content, None) else {
        return Ok(Vec::new());
    };
    let lines: Vec<&str> = content.lines().collect();
    let mut out = Vec::new();
    collect_refs_in_node(
        tree.root_node(),
        lang,
        content.as_bytes(),
        &lines,
        target_lower,
        path,
        &mut out,
    );
    Ok(out)
}

/// Adın kod içinde kullanıldığı yerleri bulur; yorum ve metin içindekiler sayılmaz, tanımlar işaretlenir.
pub fn find_references(root: &Path, name: &str) -> Result<Vec<Reference>, String> {
    let target_lower = normalize_tr_lower(name.trim());
    if target_lower.is_empty() {
        return Err("Aranacak ad boş olamaz.".to_string());
    }
    if !root.exists() {
        return Err(format!("Yol bulunamadı: {}", root.display()));
    }
    if root.is_file() {
        let Some(lang) = Lang::from_path(root) else {
            return Ok(Vec::new());
        };
        let (stamp, is_symlink) = file_stamp(root)?;
        if is_symlink || stamp.size > MAX_FILE_BYTES {
            return Ok(Vec::new());
        }
        return scan_file_references(root, lang, &target_lower);
    }
    if !root.is_dir() {
        return Err(format!("Geçersiz yol: {}", root.display()));
    }

    let collected: Mutex<Vec<Reference>> = Mutex::new(Vec::new());
    build_walker(root).build_parallel().run(|| {
        let collected = &collected;
        let target_lower = target_lower.as_str();
        Box::new(move |entry_res| {
            let Ok(entry) = entry_res else {
                return ignore::WalkState::Continue;
            };
            if !entry.file_type().is_some_and(|ft| ft.is_file()) {
                return ignore::WalkState::Continue;
            }
            let path = entry.path();
            let Some(lang) = Lang::from_path(path) else {
                return ignore::WalkState::Continue;
            };
            let Ok((stamp, is_symlink)) = file_stamp(path) else {
                return ignore::WalkState::Continue;
            };
            if is_symlink || stamp.size > MAX_FILE_BYTES {
                return ignore::WalkState::Continue;
            }
            if let Ok(refs) = scan_file_references(path, lang, target_lower)
                && !refs.is_empty()
                && let Ok(mut g) = collected.lock()
            {
                g.extend(refs);
            }
            ignore::WalkState::Continue
        })
    });

    let mut refs = collected
        .into_inner()
        .unwrap_or_else(|e| e.into_inner());
    refs.sort_by(|a, b| {
        b.is_definition
            .cmp(&a.is_definition)
            .then_with(|| a.file.cmp(&b.file))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.column.cmp(&b.column))
    });
    Ok(refs)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let av: Vec<char> = a.chars().collect();
    let bv: Vec<char> = b.chars().collect();
    if av.is_empty() {
        return bv.len();
    }
    if bv.is_empty() {
        return av.len();
    }
    let mut prev: Vec<usize> = (0..=bv.len()).collect();
    let mut curr = vec![0usize; bv.len() + 1];
    for (i, &ac) in av.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &bc) in bv.iter().enumerate() {
            let cost = usize::from(ac != bc);
            curr[j + 1] = (prev[j + 1] + 1)
                .min(curr[j] + 1)
                .min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[bv.len()]
}

/// Bulunamayan sembol için en yakın adları önerir.
pub fn suggest_symbols(root: &Path, name: &str, count: usize) -> Vec<String> {
    let query = normalize_tr_lower(name.trim());
    if query.is_empty() || count == 0 {
        return Vec::new();
    }
    let Ok(all) = list_all_symbols(root) else {
        return Vec::new();
    };
    let mut seen: HashSet<String> = HashSet::new();
    let mut scored: Vec<(usize, usize, String)> = Vec::new();
    for sym in all {
        if !seen.insert(sym.name.clone()) {
            continue;
        }
        let lower = normalize_tr_lower(&sym.name);
        let dist = edit_distance(&query, &lower);
        let sub_bonus = usize::from(!lower.contains(&query) && !query.contains(&lower));
        scored.push((sub_bonus, dist, sym.name));
    }
    scored.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    scored.into_iter().take(count).map(|(_, _, n)| n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn make_temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "minus_sym_{tag}_{}_{}",
            std::process::id(),
            next_tick()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn symbols_rust_all_cases() {
        let dir = make_temp_dir("rust");
        let file = dir.join("çalışma_örnek.rs");
        let code = r#"
// fn fake_in_comment() {}
/* struct FakeBlockComment {} */
pub const MAX_ITEMS: usize = 42;
pub type AliasId = u64;

pub struct Engine {
    pub count: usize,
}

pub enum Mode {
    Fast,
    Safe,
}

pub trait Runner {
    fn run_step(&self);
}

impl Engine {
    pub fn compute_total(
        &self,
        a: usize,
        b: usize,
    ) -> usize {
        let s = "fn fake_in_string() {}";
        let _ = s;
        a + b + self.count
    }
}

pub fn top_helper(e: &Engine) -> usize {
    e.compute_total(1, 2)
}
"#;
        fs::write(&file, code).unwrap();
        let syms = outline(&file).unwrap();
        let names: Vec<&str> = syms.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"MAX_ITEMS"));
        assert!(names.contains(&"AliasId"));
        assert!(names.contains(&"Engine"));
        assert!(names.contains(&"Mode"));
        assert!(names.contains(&"Runner"));
        assert!(names.contains(&"run_step"));
        assert!(names.contains(&"compute_total"));
        assert!(names.contains(&"top_helper"));
        assert!(!names.contains(&"fake_in_comment"));
        assert!(!names.contains(&"FakeBlockComment"));
        assert!(!names.contains(&"fake_in_string"));

        let method = syms.iter().find(|s| s.name == "compute_total").unwrap();
        assert_eq!(method.kind, SymbolKind::Method);
        assert_eq!(method.parent.as_deref(), Some("Engine"));
        assert!(method.end_line > method.line);

        let refs = find_references(&dir, "compute_total").unwrap();
        assert_eq!(refs.len(), 2);
        assert!(refs.iter().any(|r| r.is_definition));
        assert!(refs.iter().any(|r| !r.is_definition));
        assert!(find_references(&dir, "fake_in_comment").unwrap().is_empty());
        assert!(find_references(&dir, "fake_in_string").unwrap().is_empty());

        // Yarım kalmış (sözdizimi bozuk) dosya
        let broken = dir.join("bozuk.rs");
        fs::write(&broken, "pub fn intact_fn() -> i32 { 1 }\npub fn broken_fn(a: i32 {\n").unwrap();
        let broken_syms = outline(&broken).unwrap();
        assert!(broken_syms.iter().any(|s| s.name == "intact_fn"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn symbols_python_all_cases() {
        let dir = make_temp_dir("python");
        let file = dir.join("modül_çözüm.py");
        let code = r#"
# def fake_py_comment():
MAX_RETRIES = 3

class Worker:
    def process_item(
        self,
        item,
        flag=True,
    ):
        text = "def fake_py_string(): pass"
        return item

def run_worker():
    w = Worker()
    return w.process_item(1)
"#;
        fs::write(&file, code).unwrap();
        let syms = outline(&file).unwrap();
        let names: Vec<&str> = syms.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"MAX_RETRIES"));
        assert!(names.contains(&"Worker"));
        assert!(names.contains(&"process_item"));
        assert!(names.contains(&"run_worker"));
        assert!(!names.contains(&"fake_py_comment"));
        assert!(!names.contains(&"fake_py_string"));

        let method = syms.iter().find(|s| s.name == "process_item").unwrap();
        assert_eq!(method.kind, SymbolKind::Method);
        assert_eq!(method.parent.as_deref(), Some("Worker"));

        let refs = find_references(&dir, "process_item").unwrap();
        assert_eq!(refs.len(), 2);
        assert!(refs.iter().any(|r| r.is_definition));
        assert!(refs.iter().any(|r| !r.is_definition));

        let broken = dir.join("bozuk.py");
        fs::write(&broken, "def ok_py():\n    return 1\ndef broken_py(a, :\n").unwrap();
        let broken_syms = outline(&broken).unwrap();
        assert!(broken_syms.iter().any(|s| s.name == "ok_py"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn symbols_javascript_all_cases() {
        let dir = make_temp_dir("js");
        let file = dir.join("şablon_işleyici.js");
        let code = r#"
// function fakeJsComment() {}
const API_LIMIT = 50;

class Store {
    fetchData(
        id,
        opts
    ) {
        const msg = "function fakeJsString() {}";
        return id;
    }
}

export const formatLabel = (
    name
) => name.trim();

function callAll(s) {
    return s.fetchData(1, {});
}
"#;
        fs::write(&file, code).unwrap();
        let syms = outline(&file).unwrap();
        let names: Vec<&str> = syms.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"API_LIMIT"));
        assert!(names.contains(&"Store"));
        assert!(names.contains(&"fetchData"));
        assert!(names.contains(&"formatLabel"));
        assert!(names.contains(&"callAll"));
        assert!(!names.contains(&"fakeJsComment"));
        assert!(!names.contains(&"fakeJsString"));

        let method = syms.iter().find(|s| s.name == "fetchData").unwrap();
        assert_eq!(method.kind, SymbolKind::Method);
        assert_eq!(method.parent.as_deref(), Some("Store"));

        let refs = find_references(&dir, "fetchData").unwrap();
        assert_eq!(refs.len(), 2);
        assert!(refs.iter().any(|r| r.is_definition));
        assert!(refs.iter().any(|r| !r.is_definition));

        let broken = dir.join("bozuk.js");
        fs::write(&broken, "function okJs() { return 1; }\nfunction badJs( {\n").unwrap();
        assert!(outline(&broken).unwrap().iter().any(|s| s.name == "okJs"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn symbols_typescript_and_tsx_all_cases() {
        let dir = make_temp_dir("ts");
        let ts_file = dir.join("servis_özel.ts");
        let ts_code = r#"
// interface FakeTsComment {}
export interface UserRecord {
    id: string;
}
export type UserId = string;
export enum Role {
    Admin,
    Guest,
}
export class UserService {
    findById(
        id: UserId,
    ): UserRecord | null {
        const s = "class FakeTsString {}";
        return null;
    }
}
"#;
        fs::write(&ts_file, ts_code).unwrap();
        let syms = outline(&ts_file).unwrap();
        let names: Vec<&str> = syms.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"UserRecord"));
        assert!(names.contains(&"UserId"));
        assert!(names.contains(&"Role"));
        assert!(names.contains(&"UserService"));
        assert!(names.contains(&"findById"));
        assert!(!names.contains(&"FakeTsComment"));
        assert!(!names.contains(&"FakeTsString"));
        let method = syms.iter().find(|s| s.name == "findById").unwrap();
        assert_eq!(method.kind, SymbolKind::Method);
        assert_eq!(method.parent.as_deref(), Some("UserService"));

        let tsx_file = dir.join("bileşen_ğ.tsx");
        let tsx_code = r#"
export function CardView(
    props: { title: string }
) {
    return <div>{props.title}</div>;
}
"#;
        fs::write(&tsx_file, tsx_code).unwrap();
        let tsx_syms = outline(&tsx_file).unwrap();
        assert!(tsx_syms.iter().any(|s| s.name == "CardView" && s.kind == SymbolKind::Fn));

        let broken = dir.join("bozuk.ts");
        fs::write(&broken, "export type GoodType = number;\nexport interface BadIface {\n").unwrap();
        assert!(outline(&broken).unwrap().iter().any(|s| s.name == "GoodType"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn symbols_csharp_all_cases() {
        let dir = make_temp_dir("csharp");
        let file = dir.join("oyuncu_çizim.cs");
        let code = r#"
// class FakeCsComment {}
public interface IMovable {
    void Move();
}

public class Player : IMovable {
    public const int MaxHp = 100;

    public void Move(
        float dx,
        float dy
    ) {
        var s = "void FakeCsString() {}";
    }

    public void Tick() {
        Move(1f, 2f);
    }
}
"#;
        fs::write(&file, code).unwrap();
        let syms = outline(&file).unwrap();
        let names: Vec<&str> = syms.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"IMovable"));
        assert!(names.contains(&"Player"));
        assert!(names.contains(&"MaxHp"));
        assert!(names.contains(&"Move"));
        assert!(names.contains(&"Tick"));
        assert!(!names.contains(&"FakeCsComment"));
        assert!(!names.contains(&"FakeCsString"));

        let m = syms
            .iter()
            .find(|s| s.name == "Move" && s.parent.as_deref() == Some("Player"))
            .unwrap();
        assert_eq!(m.kind, SymbolKind::Method);

        let refs = find_references(&dir, "Move").unwrap();
        assert!(refs.iter().any(|r| r.is_definition));
        assert!(refs.iter().any(|r| !r.is_definition));

        let broken = dir.join("bozuk.cs");
        fs::write(&broken, "public class GoodCs { public void Ok() {} }\npublic class BadCs {\n").unwrap();
        assert!(outline(&broken).unwrap().iter().any(|s| s.name == "GoodCs"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn symbols_go_all_cases() {
        let dir = make_temp_dir("go");
        let file = dir.join("sunucu_şube.go");
        let code = r#"
package main

// func FakeGoComment() {}
const DefaultPort = 8080

type Server struct {
    Addr string
}

type Handler interface {
    Serve()
}

func (s *Server) Start(
    addr string,
) error {
    msg := "func FakeGoString() {}"
    _ = msg
    return nil
}

func main() {
    s := &Server{}
    _ = s.Start(":8080")
}
"#;
        fs::write(&file, code).unwrap();
        let syms = outline(&file).unwrap();
        let names: Vec<&str> = syms.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"DefaultPort"));
        assert!(names.contains(&"Server"));
        assert!(names.contains(&"Handler"));
        assert!(names.contains(&"Start"));
        assert!(names.contains(&"main"));
        assert!(!names.contains(&"FakeGoComment"));
        assert!(!names.contains(&"FakeGoString"));

        let m = syms.iter().find(|s| s.name == "Start").unwrap();
        assert_eq!(m.kind, SymbolKind::Method);
        assert_eq!(m.parent.as_deref(), Some("Server"));

        let refs = find_references(&dir, "Start").unwrap();
        assert_eq!(refs.len(), 2);
        assert!(refs.iter().any(|r| r.is_definition));
        assert!(refs.iter().any(|r| !r.is_definition));

        let broken = dir.join("bozuk.go");
        fs::write(&broken, "package main\nfunc OkGo() {}\nfunc BadGo( {\n").unwrap();
        assert!(outline(&broken).unwrap().iter().any(|s| s.name == "OkGo"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn symbols_cache_invalidation_gitignore_empty_and_missing() {
        let dir = make_temp_dir("infra");

        // Boş klasör
        assert!(list_all_symbols(&dir).unwrap().is_empty());
        assert!(find_symbol(&dir, "anything").unwrap().is_empty());

        // Olmayan yol
        let missing = dir.join("olmayan_yol_xyz");
        assert!(outline(&missing).is_err());
        assert!(find_symbol(&missing, "x").is_err());
        assert!(find_references(&missing, "x").is_err());

        // .gitignore kuralı
        fs::write(dir.join(".gitignore"), "ignored_dir/\n*.gen.rs\n").unwrap();
        fs::create_dir_all(dir.join("ignored_dir")).unwrap();
        fs::write(dir.join("ignored_dir").join("skip.rs"), "pub fn hidden_fn() {}").unwrap();
        fs::write(dir.join("auto.gen.rs"), "pub fn gen_fn() {}").unwrap();
        let active = dir.join("active.rs");
        fs::write(&active, "pub fn alpha_one() {}\npub fn alpha_two() {}\npub fn my_alpha_end() {}\n").unwrap();

        let all = list_all_symbols(&dir).unwrap();
        assert!(all.iter().any(|s| s.name == "alpha_one"));
        assert!(!all.iter().any(|s| s.name == "hidden_fn"));
        assert!(!all.iter().any(|s| s.name == "gen_fn"));

        // Sıralama: tam ad > ad başı > içinde geçen (büyük/küçük harf duyarsız)
        let found = find_symbol(&dir, "ALPHA_ONE").unwrap();
        assert_eq!(found[0].name, "alpha_one");
        let found2 = find_symbol(&dir, "alpha").unwrap();
        assert_eq!(found2.len(), 3);
        assert!(found2[0].name.starts_with("alpha"));
        assert!(found2[1].name.starts_with("alpha"));
        assert_eq!(found2[2].name, "my_alpha_end");

        // Yakın ad önerisi
        let suggestions = suggest_symbols(&dir, "alpha_on", 3);
        assert!(!suggestions.is_empty());
        assert_eq!(suggestions[0], "alpha_one");

        // Dosya değişince önbellek yenilenmeli (boyut + mtime değişir)
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&active, "pub fn alpha_one() {}\npub fn brand_new_symbol_after_edit() {}\n").unwrap();
        let refreshed = outline(&active).unwrap();
        assert!(refreshed.iter().any(|s| s.name == "brand_new_symbol_after_edit"));
        assert!(!refreshed.iter().any(|s| s.name == "alpha_two"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn symbols_performance_smoke() {
        // 2.000 satırlık dosyada file_outline hızı
        let dir = make_temp_dir("perf");
        let big = dir.join("big.rs");
        let mut src = String::with_capacity(64 * 1024);
        for i in 0..400 {
            src.push_str(&format!(
                "pub fn func_{i}(x: i32) -> i32 {{\n    let a = x + 1;\n    let b = a * 2;\n    let c = b - 3;\n    c\n}}\n"
            ));
        }
        assert!(src.lines().count() >= 2000);
        fs::write(&big, &src).unwrap();

        let t0 = Instant::now();
        let syms = outline(&big).unwrap();
        let outline_ms = t0.elapsed().as_millis();
        assert_eq!(syms.len(), 400);

        // Depo taraması (ilk ve ikinci arama)
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..");
        let t1 = Instant::now();
        let r1 = find_symbol(&repo_root, "analyze_project").unwrap();
        let first_ms = t1.elapsed().as_millis();
        assert!(!r1.is_empty());

        let t2 = Instant::now();
        let r2 = find_symbol(&repo_root, "analyze_project").unwrap();
        let second_ms = t2.elapsed().as_millis();
        assert_eq!(r1.len(), r2.len());

        eprintln!(
            "[symbols_perf] outline_2000_lines={}ms, repo_first_find={}ms, repo_second_find={}ms",
            outline_ms, first_ms, second_ms
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
