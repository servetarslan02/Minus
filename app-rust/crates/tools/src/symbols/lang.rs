//! Desteklenen diller ve sembol türleri.

use super::*;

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
    pub(super) fn has_methods(self) -> bool {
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
    pub(super) folded: String,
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
pub(super) enum Lang {
    Rust,
    Python,
    JavaScript,
    TypeScript,
    Tsx,
    CSharp,
    Go,
}

impl Lang {
    pub(super) fn from_path(path: &Path) -> Option<Self> {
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

    pub(super) fn grammar(self) -> Language {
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

    pub(super) fn parse(self, source: &str) -> Result<Tree, String> {
        let mut parser = Parser::new();
        parser.set_language(&self.grammar()).map_err(|e| format!("the parser could not be loaded: {e}"))?;
        let started = Instant::now();
        let mut too_long = |_: &ParseState| started.elapsed() > PARSE_BUDGET;
        parser
            .parse_with_options(&mut |at, _| source.as_bytes().get(at..).unwrap_or_default(), None, Some(ParseOptions::new().progress_callback(&mut too_long)))
            .ok_or_else(|| "the file takes too long to parse".into())
    }
}

pub(super) fn text<'s>(node: Node<'_>, source: &'s str) -> &'s str {
    source.get(node.byte_range()).unwrap_or("")
}

pub(super) fn named<'t>(node: Node<'t>, field: &str, kind: SymbolKind) -> Vec<(Node<'t>, SymbolKind)> {
    node.children_by_field_name(field, &mut node.walk()).filter(Node::is_named).map(|n| (n, kind)).collect()
}

pub(super) fn is_function_value(node: Node<'_>) -> bool {
    matches!(node.kind(), "arrow_function" | "function_expression" | "generator_function")
}

pub(super) fn is_python_const(name: &str) -> bool {
    name.len() > 1 && name.chars().any(|c| c.is_ascii_uppercase()) && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}
