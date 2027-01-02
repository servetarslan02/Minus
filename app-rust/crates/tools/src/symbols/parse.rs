//! Bir dosyanın sembollerini ve başvurularını çıkarır.

use super::*;

/// Bu düğümün tanımladığı adlar. Bütün dillerin tanım kuralları yalnızca buradadır; özet de kullanım araması da bunu okur.
pub(super) fn definitions<'t>(lang: Lang, node: Node<'t>, source: &str) -> Vec<(Node<'t>, SymbolKind)> {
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
pub(super) fn bare_type_name(raw: &str) -> Option<Arc<str>> {
    let name = raw.split('<').next()?.rsplit("::").next()?.trim_start_matches(['&', '*']).trim();
    let name = name.strip_prefix("mut ").or_else(|| name.strip_prefix("dyn ")).unwrap_or(name).trim();
    (!name.is_empty()).then(|| name.into())
}

/// Go'da metodun sahibi, adından önce yazan alıcının tipidir.
pub(super) fn go_receiver(node: Node<'_>, source: &str) -> Option<Arc<str>> {
    let declared = text(node.child_by_field_name("receiver")?, source).trim_matches(['(', ')']).split('[').next()?;
    bare_type_name(declared.split_whitespace().last()?)
}

pub(super) fn one_line(raw: &str, max_chars: usize) -> String {
    let flat = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.char_indices().nth(max_chars) {
        Some((cut, _)) => format!("{}…", &flat[..cut]),
        None => flat,
    }
}

/// Satır; sıkıştırılmış dosyanın dev satırından yalnızca eşleşmenin çevresi.
pub(super) fn around(line: &str, at: usize) -> String {
    if line.len() <= 4 * SIGNATURE_CHARS {
        return one_line(line, SIGNATURE_CHARS);
    }
    let edge = |i: usize| (0..=i.min(line.len())).rev().find(|i| line.is_char_boundary(*i)).unwrap_or(0);
    format!("…{}", one_line(&line[edge(at.saturating_sub(SIGNATURE_CHARS / 2))..edge(at + SIGNATURE_CHARS)], SIGNATURE_CHARS))
}

pub(super) fn signature(node: Node<'_>, source: &str) -> String {
    // `const ad = () => {…}` biçiminde gövde değerin içindedir.
    let body = node.child_by_field_name("body").or_else(|| node.child_by_field_name("value").filter(|v| is_function_value(*v))?.child_by_field_name("body"));
    let end = body.map_or(node.end_byte(), |b| b.start_byte());
    one_line(source.get(node.start_byte()..end).unwrap_or("").trim_end().trim_end_matches('{'), SIGNATURE_CHARS)
}

#[derive(Clone)]
pub(super) struct Scope {
    pub(super) name: Arc<str>,
    pub(super) methods: bool,
}

/// Ağaç özyinelemesiz gezilir: derin iç içe geçmiş (sıkıştırılmış, üretilmiş) dosya yığını taşırıp programı kapatamaz.
pub(super) fn symbols_in(file: &Path, lang: Lang, source: &str) -> Result<Vec<Symbol>, String> {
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

pub(super) fn is_identifier(node: Node<'_>) -> bool {
    let kind = node.kind();
    node.child_count() == 0 && (kind.ends_with("identifier") || kind == "shorthand_property_identifier_pattern")
}

/// Yorum ve metin içinde ayrıştırıcı ad düğümü üretmez; metnin içine yerleştirilmiş kod (`${ad}`) ise sayılır.
pub(super) fn references_in(file: &Path, lang: Lang, source: &str, same: &dyn Fn(&str) -> bool) -> Result<Vec<Reference>, String> {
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
