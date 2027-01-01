//! Kod zekâsı: dosyadaki tanımlar, bir adın tanımı ve kullanıldığı yerler. Gerçek ayrıştırıcıya (tree-sitter) dayanır.
//! Yalnızca sorulunca çalışır; arka planda iş parçacığı, zamanlayıcı ya da dosya izleyicisi yoktur.
use ignore::{WalkBuilder, WalkState};
use minus_memory::normalize_tr_lower;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};
use tree_sitter::{Language, Node, ParseOptions, ParseState, Parser, Tree};

const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// Bellekte tutulan en çok sembol; yaklaşık 50 MB eder.
const MAX_CACHED_SYMBOLS: usize = 200_000;
/// Çok geniş bir klasör (ör. bütün disk) verilirse arama burada kesilir ve eksik olduğu söylenir.
const SCAN_BUDGET: Duration = Duration::from_secs(10);
/// Bir dosyanın ayrıştırılması en çok bu kadar sürer; bozuk ya da üretilmiş tek dosya aramayı bekletmez.
const PARSE_BUDGET: Duration = Duration::from_secs(2);
const SIGNATURE_CHARS: usize = 140;
const SKIP_DIRS: &[&str] = &["node_modules", "target", "dist", "ui-dist", "__pycache__", "venv", "yedekler"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    Macro,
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
            Self::Macro => "macro",
        }
    }

    /// İçindeki işlev metot sayılır.
    fn has_methods(self) -> bool {
        matches!(self, Self::Struct | Self::Class | Self::Enum | Self::Trait | Self::Interface)
    }
}

#[derive(Debug, Clone)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    pub file: Arc<Path>,
    pub line: usize,
    pub end_line: usize,
    /// İçinde bulunduğu tip ya da işlev.
    pub parent: Option<Arc<str>>,
    pub signature: String,
    folded: String,
}

#[derive(Debug, Clone)]
pub struct Reference {
    pub file: Arc<Path>,
    pub line: usize,
    pub column: usize,
    pub is_definition: bool,
    pub text: String,
}

/// `complete` yanlışsa süre dolduğu için bütün dosyalara bakılamamıştır.
#[derive(Debug)]
pub struct Found<T> {
    pub items: Vec<T>,
    pub complete: bool,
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
        Some(match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "rs" => Self::Rust,
            "py" | "pyi" => Self::Python,
            "js" | "mjs" | "cjs" | "jsx" => Self::JavaScript,
            "ts" | "mts" | "cts" => Self::TypeScript,
            "tsx" => Self::Tsx,
            "cs" => Self::CSharp,
            "go" => Self::Go,
            _ => return None,
        })
    }

    fn grammar(self) -> Language {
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

    fn parse(self, source: &str) -> Result<Tree, String> {
        let mut parser = Parser::new();
        parser.set_language(&self.grammar()).map_err(|e| format!("the parser could not be loaded: {e}"))?;
        let started = Instant::now();
        let mut too_long = |_: &ParseState| started.elapsed() > PARSE_BUDGET;
        parser
            .parse_with_options(&mut |at, _| source.as_bytes().get(at..).unwrap_or_default(), None, Some(ParseOptions::new().progress_callback(&mut too_long)))
            .ok_or_else(|| "the file takes too long to parse".into())
    }
}

fn text<'s>(node: Node<'_>, source: &'s str) -> &'s str {
    source.get(node.byte_range()).unwrap_or("")
}

fn named<'t>(node: Node<'t>, field: &str, kind: SymbolKind) -> Vec<(Node<'t>, SymbolKind)> {
    node.children_by_field_name(field, &mut node.walk()).filter(Node::is_named).map(|n| (n, kind)).collect()
}

fn is_function_value(node: Node<'_>) -> bool {
    matches!(node.kind(), "arrow_function" | "function_expression" | "generator_function")
}

fn is_python_const(name: &str) -> bool {
    name.len() > 1 && name.chars().any(|c| c.is_ascii_uppercase()) && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// Bu düğümün tanımladığı adlar. Bütün dillerin tanım kuralları yalnızca buradadır; özet de kullanım araması da bunu okur.
fn definitions<'t>(lang: Lang, node: Node<'t>, source: &str) -> Vec<(Node<'t>, SymbolKind)> {
    use SymbolKind::{Class, Const, Enum, Fn, Interface, Macro, Method, Struct, Trait, Type};
    let kind = match (lang, node.kind()) {
        (Lang::Rust, "function_item" | "function_signature_item") => Fn,
        (Lang::Rust, "struct_item" | "union_item") => Struct,
        (Lang::Rust, "enum_item") => Enum,
        (Lang::Rust, "trait_item") => Trait,
        (Lang::Rust, "type_item" | "associated_type") => Type,
        (Lang::Rust, "const_item" | "static_item") => Const,
        (Lang::Rust, "macro_definition") => Macro,

        (Lang::Python, "function_definition") => Fn,
        (Lang::Python, "class_definition") => Class,
        (Lang::Python, "assignment") => {
            let top = node.parent().and_then(|p| p.parent()).is_some_and(|p| p.kind() == "module");
            return node.child_by_field_name("left").filter(|n| top && n.kind() == "identifier" && is_python_const(text(*n, source))).map(|n| (n, Const)).into_iter().collect();
        }

        (Lang::JavaScript | Lang::TypeScript | Lang::Tsx, kind) => match kind {
            "function_declaration" | "generator_function_declaration" | "function_signature" => Fn,
            "class_declaration" | "abstract_class_declaration" => Class,
            "method_definition" | "method_signature" | "abstract_method_signature" => Method,
            "interface_declaration" => Interface,
            "type_alias_declaration" => Type,
            "enum_declaration" => Enum,
            "public_field_definition" | "field_definition" if node.child_by_field_name("value").is_some_and(is_function_value) => {
                return named(node, if kind == "field_definition" { "property" } else { "name" }, Method);
            }
            "variable_declarator" => {
                let Some(name) = node.child_by_field_name("name").filter(|n| n.kind() == "identifier") else { return Vec::new() };
                if node.child_by_field_name("value").is_some_and(is_function_value) {
                    return vec![(name, Fn)];
                }
                let declaration = node.parent();
                let constant = declaration.and_then(|d| d.child(0)).is_some_and(|word| word.kind() == "const");
                let top = declaration.and_then(|d| d.parent()).is_some_and(|p| matches!(p.kind(), "program" | "export_statement"));
                return if constant && top { vec![(name, Const)] } else { Vec::new() };
            }
            _ => return Vec::new(),
        },

        (Lang::CSharp, "class_declaration" | "record_declaration") => Class,
        (Lang::CSharp, "struct_declaration") => Struct,
        (Lang::CSharp, "interface_declaration") => Interface,
        (Lang::CSharp, "enum_declaration") => Enum,
        (Lang::CSharp, "method_declaration" | "constructor_declaration") => Method,
        (Lang::CSharp, "local_function_statement") => Fn,
        (Lang::CSharp, "delegate_declaration") => Type,
        (Lang::CSharp, "variable_declarator") => {
            let field = node.parent().and_then(|p| p.parent()).filter(|f| f.kind() == "field_declaration");
            let constant = field.is_some_and(|f| f.children(&mut f.walk()).any(|c| c.kind() == "modifier" && text(c, source) == "const"));
            return if constant { named(node, "name", Const) } else { Vec::new() };
        }

        (Lang::Go, "function_declaration") => Fn,
        (Lang::Go, "method_declaration" | "method_elem") => Method,
        (Lang::Go, "const_spec") => Const,
        (Lang::Go, "type_alias") => Type,
        (Lang::Go, "type_spec") => match node.child_by_field_name("type").map(|t| t.kind()) {
            Some("struct_type") => Struct,
            Some("interface_type") => Interface,
            _ => Type,
        },
        _ => return Vec::new(),
    };
    named(node, "name", kind)
}

/// `a::b::Foo<T>` ve `&mut Foo` için `Foo`.
fn bare_type_name(raw: &str) -> Option<Arc<str>> {
    let name = raw.split('<').next()?.rsplit("::").next()?.trim_start_matches(['&', '*']).trim();
    let name = name.strip_prefix("mut ").or_else(|| name.strip_prefix("dyn ")).unwrap_or(name).trim();
    (!name.is_empty()).then(|| name.into())
}

/// Go'da metodun sahibi, adından önce yazan alıcının tipidir.
fn go_receiver(node: Node<'_>, source: &str) -> Option<Arc<str>> {
    let declared = text(node.child_by_field_name("receiver")?, source).trim_matches(['(', ')']).split('[').next()?;
    bare_type_name(declared.split_whitespace().last()?)
}

fn one_line(raw: &str, max_chars: usize) -> String {
    let flat = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.char_indices().nth(max_chars) {
        Some((cut, _)) => format!("{}…", &flat[..cut]),
        None => flat,
    }
}

/// Satır; sıkıştırılmış dosyanın dev satırından yalnızca eşleşmenin çevresi.
fn around(line: &str, at: usize) -> String {
    if line.len() <= 4 * SIGNATURE_CHARS {
        return one_line(line, SIGNATURE_CHARS);
    }
    let edge = |i: usize| (0..=i.min(line.len())).rev().find(|i| line.is_char_boundary(*i)).unwrap_or(0);
    format!("…{}", one_line(&line[edge(at.saturating_sub(SIGNATURE_CHARS / 2))..edge(at + SIGNATURE_CHARS)], SIGNATURE_CHARS))
}

fn signature(node: Node<'_>, source: &str) -> String {
    // `const ad = () => {…}` biçiminde gövde değerin içindedir.
    let body = node.child_by_field_name("body").or_else(|| node.child_by_field_name("value").filter(|v| is_function_value(*v))?.child_by_field_name("body"));
    let end = body.map_or(node.end_byte(), |b| b.start_byte());
    one_line(source.get(node.start_byte()..end).unwrap_or("").trim_end().trim_end_matches('{'), SIGNATURE_CHARS)
}

#[derive(Clone)]
struct Scope {
    name: Arc<str>,
    methods: bool,
}

/// Ağaç özyinelemesiz gezilir: derin iç içe geçmiş (sıkıştırılmış, üretilmiş) dosya yığını taşırıp programı kapatamaz.
fn symbols_in(file: &Path, lang: Lang, source: &str) -> Result<Vec<Symbol>, String> {
    let tree = lang.parse(source)?;
    let file: Arc<Path> = file.into();
    let mut out = Vec::new();
    let mut stack: Vec<(Node<'_>, Option<Scope>)> = vec![(tree.root_node(), None)];
    while let Some((node, scope)) = stack.pop() {
        let found = definitions(lang, node, source);
        let mut inner = scope.clone();
        for &(name_node, kind) in &found {
            let name = text(name_node, source).trim();
            if name.is_empty() {
                continue;
            }
            let receiver = if lang == Lang::Go && node.kind() == "method_declaration" { go_receiver(node, source) } else { None };
            let kind = if kind == SymbolKind::Fn && scope.as_ref().is_some_and(|s| s.methods) { SymbolKind::Method } else { kind };
            out.push(Symbol {
                name: name.into(),
                kind,
                file: file.clone(),
                line: node.start_position().row + 1,
                end_line: node.end_position().row + 1,
                parent: receiver.or_else(|| scope.as_ref().map(|s| s.name.clone())),
                signature: signature(node, source),
                folded: normalize_tr_lower(name),
            });
            if !matches!(kind, SymbolKind::Const | SymbolKind::Type | SymbolKind::Macro) {
                inner = Some(Scope { name: name.into(), methods: kind.has_methods() });
            }
        }
        if node.kind() == "impl_item" {
            inner = node.child_by_field_name("type").and_then(|t| bare_type_name(text(t, source))).map(|name| Scope { name, methods: true });
        }
        stack.extend(node.named_children(&mut node.walk()).map(|child| (child, inner.clone())));
    }
    out.sort_by_key(|s| (s.line, s.end_line));
    Ok(out)
}

fn is_identifier(node: Node<'_>) -> bool {
    let kind = node.kind();
    node.child_count() == 0 && (kind.ends_with("identifier") || kind == "shorthand_property_identifier_pattern")
}

/// Yorum ve metin içinde ayrıştırıcı ad düğümü üretmez; metnin içine yerleştirilmiş kod (`${ad}`) ise sayılır.
fn references_in(file: &Path, lang: Lang, source: &str, same: &dyn Fn(&str) -> bool) -> Result<Vec<Reference>, String> {
    let tree = lang.parse(source)?;
    let file: Arc<Path> = file.into();
    let mut lines: Option<Vec<&str>> = None;
    let mut out = Vec::new();
    // Üst düğüm yığında taşınır: `Node::parent` her seferinde kökten aradığı için derin dosyada çok yavaştır.
    let mut stack: Vec<(Node<'_>, Option<Node<'_>>)> = vec![(tree.root_node(), None)];
    while let Some((node, parent)) = stack.pop() {
        if !is_identifier(node) {
            stack.extend(node.named_children(&mut node.walk()).map(|child| (child, Some(node))));
            continue;
        }
        if !same(text(node, source).trim_start_matches('#')) {
            continue;
        }
        let at = node.start_position();
        let line = lines.get_or_insert_with(|| source.lines().collect()).get(at.row).copied().unwrap_or("");
        out.push(Reference {
            file: file.clone(),
            line: at.row + 1,
            column: at.column + 1,
            is_definition: parent.is_some_and(|p| definitions(lang, p, source).iter().any(|(n, _)| n.id() == node.id())),
            text: around(line, at.column),
        });
    }
    // Aynı satır bir kez yazılır; tanım varsa satır tanımdır.
    out.sort_by_key(|r| (r.line, !r.is_definition, r.column));
    out.dedup_by_key(|r| r.line);
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    size: u64,
}

/// Sembolik bağ, klasör ve çok büyük dosya okunmaz.
fn stamp_of(path: &Path) -> Result<Stamp, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("{} is larger than 2 MB", path.display()));
    }
    Ok(Stamp { modified: meta.modified().ok(), size: meta.len() })
}

/// UTF-8 olmayan (eski Windows kodlamalı) dosya da okunur; bozuk harfler ad aramasını engellemez.
fn read_source(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Ok(String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
}

struct Cached {
    stamp: Stamp,
    used: u64,
    symbols: Arc<[Symbol]>,
}

#[derive(Default)]
struct Cache {
    files: HashMap<PathBuf, Cached>,
    symbols: usize,
}

static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Mutex::default);
static CLOCK: AtomicU64 = AtomicU64::new(0);

fn cache() -> MutexGuard<'static, Cache> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner())
}

impl Cache {
    fn get(&mut self, path: &Path, stamp: Stamp, now: u64) -> Option<Arc<[Symbol]>> {
        let hit = self.files.get_mut(path).filter(|c| c.stamp == stamp)?;
        hit.used = now;
        Some(hit.symbols.clone())
    }

    /// Yer yoksa bu aramadan önce en son kullanılanlar çıkar. Aynı aramanın dosyaları birbirini çıkarmaz:
    /// sınırdan büyük projede sığan kısım yine hızlı kalır.
    fn put(&mut self, path: PathBuf, stamp: Stamp, symbols: Arc<[Symbol]>, now: u64, limit: usize) {
        if let Some(old) = self.files.remove(&path) {
            self.symbols -= old.symbols.len();
        }
        if self.symbols + symbols.len() > limit {
            let mut old: Vec<(u64, PathBuf)> = self.files.iter().filter(|(_, c)| c.used < now).map(|(p, c)| (c.used, p.clone())).collect();
            old.sort_unstable();
            for (_, p) in old {
                if self.symbols + symbols.len() <= limit * 3 / 4 {
                    break;
                }
                self.symbols -= self.files.remove(&p).map_or(0, |c| c.symbols.len());
            }
        }
        if self.symbols + symbols.len() <= limit {
            self.symbols += symbols.len();
            self.files.insert(path, Cached { stamp, used: now, symbols });
        }
    }
}

fn cached_symbols(path: &Path, lang: Lang, now: u64) -> Result<Arc<[Symbol]>, String> {
    let stamp = stamp_of(path)?;
    if let Some(hit) = cache().get(path, stamp, now) {
        return Ok(hit);
    }
    let symbols: Arc<[Symbol]> = symbols_in(path, lang, &read_source(path)?)?.into();
    cache().put(path.into(), stamp, symbols.clone(), now, MAX_CACHED_SYMBOLS);
    Ok(symbols)
}

fn tick() -> u64 {
    CLOCK.fetch_add(1, Ordering::Relaxed) + 1
}

/// Tek dosyadaki semboller, satır sırasıyla.
pub fn outline(file: &Path) -> Result<Arc<[Symbol]>, String> {
    let lang = Lang::from_path(file).ok_or("supported files: .rs .py .js .jsx .ts .tsx .cs .go; use read_file for others")?;
    cached_symbols(file, lang, tick())
}

/// Kod dosyalarını paralel gezer. `.gitignore` uygulanır; gizli, üretilmiş ve bağ olan klasörlere girilmez.
fn scan<T: Send>(root: &Path, blocked: &(dyn Fn(&Path) -> bool + Sync), each: &(dyn Fn(&Path, Lang) -> Vec<T> + Sync)) -> Result<Found<T>, String> {
    if !root.exists() {
        return Err(format!("path not found: {}", root.display()));
    }
    let (items, complete, started) = (Mutex::new(Vec::new()), AtomicBool::new(true), Instant::now());
    let mut walk = WalkBuilder::new(root);
    walk.git_global(false).require_git(false).filter_entry(|entry| {
        let skip = entry.file_type().is_some_and(|t| t.is_dir()) && SKIP_DIRS.iter().any(|s| entry.file_name().eq_ignore_ascii_case(s));
        entry.depth() == 0 || !skip
    });
    walk.build_parallel().run(|| {
        Box::new(|entry| {
            if started.elapsed() > SCAN_BUDGET {
                complete.store(false, Ordering::Relaxed);
                return WalkState::Quit;
            }
            let Ok(entry) = entry else { return WalkState::Continue };
            let path = entry.path();
            if entry.file_type().is_some_and(|t| t.is_file())
                && let Some(lang) = Lang::from_path(path)
                && !blocked(path)
            {
                let mut found = each(path, lang);
                if !found.is_empty() {
                    items.lock().unwrap_or_else(|e| e.into_inner()).append(&mut found);
                }
            }
            WalkState::Continue
        })
    });
    Ok(Found { items: items.into_inner().unwrap_or_else(|e| e.into_inner()), complete: complete.into_inner() })
}

/// Kök altındaki bütün semboller, dosya ve satır sırasıyla.
pub fn list_all_symbols(root: &Path, blocked: &(dyn Fn(&Path) -> bool + Sync)) -> Result<Found<Symbol>, String> {
    let now = tick();
    let mut all = scan(root, blocked, &|path, lang| cached_symbols(path, lang, now).map(|s| s.to_vec()).unwrap_or_default())?;
    all.items.sort_by(|a, b| a.file.cmp(&b.file).then(a.line.cmp(&b.line)));
    Ok(all)
}

/// Aranan ada yakınlık: harfi harfine aynı, harf büyüklüğü farklı, ad başı, ad içi. Küçük olan öndedir.
pub fn closeness(symbol: &Symbol, name: &str, folded: &str) -> Option<u8> {
    if symbol.name == name {
        Some(0)
    } else if symbol.folded == folded {
        Some(1)
    } else if symbol.folded.starts_with(folded) {
        Some(2)
    } else {
        symbol.folded.contains(folded).then_some(3)
    }
}

/// Ada göre tanım arar; en yakın olan öndedir.
pub fn find_symbol(root: &Path, name: &str, blocked: &(dyn Fn(&Path) -> bool + Sync)) -> Result<Found<Symbol>, String> {
    let name = name.trim();
    let folded = normalize_tr_lower(name);
    if folded.is_empty() {
        return Err("name is empty".into());
    }
    let now = tick();
    let mut found = scan(root, blocked, &|path, lang| {
        let symbols = cached_symbols(path, lang, now).unwrap_or_else(|_| Arc::new([]));
        symbols.iter().filter_map(|s| Some((closeness(s, name, &folded)?, s.clone()))).collect()
    })?;
    found.items.sort_by(|(ta, a), (tb, b)| ta.cmp(tb).then(a.name.len().cmp(&b.name.len())).then_with(|| a.file.cmp(&b.file)).then(a.line.cmp(&b.line)));
    Ok(Found { items: found.items.into_iter().map(|(_, s)| s).collect(), complete: found.complete })
}

/// Adın kodda geçtiği yerler, tanımı önde. Harfi harfine aynı ad hiç yoksa harf büyüklüğü önemsenmez.
pub fn find_references(root: &Path, name: &str, blocked: &(dyn Fn(&Path) -> bool + Sync)) -> Result<Found<Reference>, String> {
    let name = name.trim().trim_start_matches('#');
    let folded = normalize_tr_lower(name);
    if folded.is_empty() {
        return Err("name is empty".into());
    }
    let search = |mentions: &(dyn Fn(&str) -> bool + Sync), same: &(dyn Fn(&str) -> bool + Sync)| {
        scan(root, blocked, &|path, lang| {
            let source = stamp_of(path).and_then(|_| read_source(path)).unwrap_or_default();
            // Adın hiç geçmediği dosya ayrıştırılmaz.
            if mentions(&source) { references_in(path, lang, &source, same).unwrap_or_default() } else { Vec::new() }
        })
    };
    let mut found = search(&|source| source.contains(name), &|word| word == name)?;
    if found.items.is_empty() && found.complete {
        found = search(&|source| normalize_tr_lower(source).contains(&folded), &|word| normalize_tr_lower(word) == folded)?;
    }
    found.items.sort_by(|a, b| b.is_definition.cmp(&a.is_definition).then_with(|| a.file.cmp(&b.file)).then(a.line.cmp(&b.line)).then(a.column.cmp(&b.column)));
    Ok(found)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ac) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, bc) in b.iter().enumerate() {
            let replaced = diagonal + usize::from(ac != *bc);
            diagonal = row[j + 1];
            row[j + 1] = replaced.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[b.len()]
}

/// Bulunamayan ad için yazılışı en yakın tanımlar.
pub fn suggest_symbols(root: &Path, name: &str, count: usize, blocked: &(dyn Fn(&Path) -> bool + Sync)) -> Vec<String> {
    let folded = normalize_tr_lower(name.trim());
    let Ok(all) = list_all_symbols(root, blocked) else { return Vec::new() };
    let mut seen = HashSet::new();
    let mut scored: Vec<(usize, &str)> = all.items.iter().filter(|s| seen.insert(s.name.as_str())).map(|s| (edit_distance(&folded, &s.folded), s.name.as_str())).collect();
    scored.sort_unstable();
    scored.into_iter().take(count).map(|(_, n)| n.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: &(dyn Fn(&Path) -> bool + Sync) = &|_| false;

    fn refs_of(root: &Path, name: &str) -> Vec<Reference> {
        find_references(root, name, OPEN).unwrap().items
    }

    fn find(root: &Path, name: &str) -> Vec<Symbol> {
        find_symbol(root, name, OPEN).unwrap().items
    }

    fn make_temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "minus_sym_{tag}_{}_{}",
            std::process::id(),
            tick()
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

        let refs = refs_of(&dir, "compute_total");
        assert_eq!(refs.len(), 2);
        assert!(refs.iter().any(|r| r.is_definition));
        assert!(refs.iter().any(|r| !r.is_definition));
        assert!(refs_of(&dir, "fake_in_comment").is_empty());
        assert!(refs_of(&dir, "fake_in_string").is_empty());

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

        let refs = refs_of(&dir, "process_item");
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

        let refs = refs_of(&dir, "fetchData");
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

        let refs = refs_of(&dir, "Move");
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

        let refs = refs_of(&dir, "Start");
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
        assert!(list_all_symbols(&dir, OPEN).unwrap().items.is_empty());
        assert!(find(&dir, "anything").is_empty());

        // Olmayan yol
        let missing = dir.join("olmayan_yol_xyz");
        assert!(outline(&missing).is_err());
        assert!(find_symbol(&missing, "x", OPEN).is_err());
        assert!(find_references(&missing, "x", OPEN).is_err());

        // .gitignore kuralı
        fs::write(dir.join(".gitignore"), "ignored_dir/\n*.gen.rs\n").unwrap();
        fs::create_dir_all(dir.join("ignored_dir")).unwrap();
        fs::write(dir.join("ignored_dir").join("skip.rs"), "pub fn hidden_fn() {}").unwrap();
        fs::write(dir.join("auto.gen.rs"), "pub fn gen_fn() {}").unwrap();
        let active = dir.join("active.rs");
        fs::write(&active, "pub fn alpha_one() {}\npub fn alpha_two() {}\npub fn my_alpha_end() {}\n").unwrap();

        let all = list_all_symbols(&dir, OPEN).unwrap().items;
        assert!(all.iter().any(|s| s.name == "alpha_one"));
        assert!(!all.iter().any(|s| s.name == "hidden_fn"));
        assert!(!all.iter().any(|s| s.name == "gen_fn"));

        // Sıralama: tam ad > ad başı > içinde geçen (büyük/küçük harf duyarsız)
        let found = find(&dir, "ALPHA_ONE");
        assert_eq!(found[0].name, "alpha_one");
        let found2 = find(&dir, "alpha");
        assert_eq!(found2.len(), 3);
        assert!(found2[0].name.starts_with("alpha"));
        assert!(found2[1].name.starts_with("alpha"));
        assert_eq!(found2[2].name, "my_alpha_end");

        // Yakın ad önerisi
        let suggestions = suggest_symbols(&dir, "alpha_on", 3, OPEN);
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
        let r1 = find(&repo_root, "analyze_project");
        let first_ms = t1.elapsed().as_millis();
        assert!(!r1.is_empty());

        let t2 = Instant::now();
        let r2 = find(&repo_root, "analyze_project");
        let second_ms = t2.elapsed().as_millis();
        assert_eq!(r1.len(), r2.len());

        eprintln!(
            "[symbols_perf] outline_2000_lines={}ms, repo_first_find={}ms, repo_second_find={}ms",
            outline_ms, first_ms, second_ms
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// Özyinelemeli gezinti bu dosyalarda yığını taşırır ve bütün programı kapatırdı.
    #[test]
    fn deeply_nested_code_does_not_overflow_the_stack() {
        let dir = make_temp_dir("derin");
        let (open, close) = ("[".repeat(20_000), "]".repeat(20_000));
        fs::write(dir.join("a.min.js"), format!("function derin() {{ return {open}hedef{close}; }}")).unwrap();
        fs::write(dir.join("b.py"), format!("def toplam():\n    return {}hedef", "hedef + ".repeat(20_000))).unwrap();
        let (root, done) = (dir.clone(), std::thread::Builder::new().stack_size(512 * 1024));
        done.spawn(move || {
            let started = Instant::now();
            assert_eq!(find(&root, "derin").len(), 1);
            let uses = refs_of(&root, "hedef");
            assert_eq!(uses.len(), 2);
            assert!(uses.iter().all(|r| r.text.contains("hedef") && r.text.chars().count() < 200));
            assert!(started.elapsed() < SCAN_BUDGET);
        }).unwrap().join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn short_forms_templates_and_private_members_count_as_uses() {
        let dir = make_temp_dir("kisa");
        fs::write(dir.join("a.js"), "const veri = 1;\nconst o = { veri };\nconst { veri: x } = o;\nconst s = `${veri} veri`;\nclass A { #veri = 2; oku() { return this.#veri; } }\n").unwrap();
        let lines: Vec<usize> = refs_of(&dir, "veri").iter().map(|r| r.line).collect();
        assert_eq!(lines, [1, 2, 3, 4, 5]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_that_differs_only_in_case_is_another_name() {
        let dir = make_temp_dir("harf");
        fs::write(dir.join("a.rs"), "struct Engine;\nfn f(engine: Engine) { let _ = engine; }\n").unwrap();
        assert_eq!(refs_of(&dir, "Engine").len(), 2);
        assert_eq!(refs_of(&dir, "engine").len(), 1);
        assert_eq!(refs_of(&dir, "ENGINE").len(), 2, "aynısı yoksa harf büyüklüğü önemsenmez");
        assert_eq!(find(&dir, "engine")[0].name, "Engine");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn inner_functions_statics_macros_and_old_encodings_are_found() {
        let dir = make_temp_dir("ic");
        fs::write(dir.join("a.rs"), "static SAYAC: u8 = 0;\nmacro_rules! yaz { () => {} }\nimpl<T> Kutu<T> {\n    fn dis(&self) {\n        fn ic() {}\n        ic();\n    }\n}\n").unwrap();
        // Windows-1254 ile yazılmış yorum (ş, ğ) UTF-8 değildir.
        fs::write(dir.join("b.cs"), b"// \xfe\xf0\npublic class Oyuncu { public void Vur() {} }\n").unwrap();
        let of = |name: &str| find(&dir, name).first().map(|s| (s.kind.as_str(), s.parent.as_deref().unwrap_or("").to_string()));
        assert_eq!(of("SAYAC"), Some(("const", String::new())));
        assert_eq!(of("yaz"), Some(("macro", String::new())));
        assert_eq!(of("dis"), Some(("method", "Kutu".into())));
        assert_eq!(of("ic"), Some(("fn", "dis".into())));
        assert_eq!(of("Vur"), Some(("method", "Oyuncu".into())));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn blocked_files_never_show_up_not_even_as_a_suggestion() {
        let dir = make_temp_dir("gizli");
        fs::write(dir.join("sir.py"), "def gizli_is(): pass\n").unwrap();
        let blocked: &(dyn Fn(&Path) -> bool + Sync) = &|p| p.ends_with("sir.py");
        assert!(find_symbol(&dir, "gizli_is", blocked).unwrap().items.is_empty());
        assert!(find_references(&dir, "gizli_is", blocked).unwrap().items.is_empty());
        assert!(suggest_symbols(&dir, "gizli", 3, blocked).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_full_cache_drops_the_oldest_and_never_its_own_scan() {
        let one: Arc<[Symbol]> = symbols_in(Path::new("a.rs"), Lang::Rust, "fn a() {}").unwrap().into();
        let stamp = Stamp { modified: None, size: 1 };
        let mut cache = Cache::default();
        for (i, name) in ["a", "b", "c", "d"].into_iter().enumerate() {
            cache.put(name.into(), stamp, one.clone(), i as u64, 4);
        }
        assert!(cache.get(Path::new("a"), stamp, 10).is_some());
        cache.put("e".into(), stamp, one.clone(), 11, 4);
        assert!(cache.files.contains_key(Path::new("a")) && !cache.files.contains_key(Path::new("b")), "yeni kullanılan kalır");
        for name in ["f", "g", "h", "i", "j"] {
            cache.put(name.into(), stamp, one.clone(), 11, 4);
        }
        assert!(cache.files.contains_key(Path::new("e")) && cache.symbols == cache.files.len() && cache.symbols <= 4);
        assert!(cache.get(Path::new("e"), Stamp { modified: None, size: 2 }, 12).is_none(), "değişen dosya yeniden okunur");
    }
}
