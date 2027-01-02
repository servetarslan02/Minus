//! qwen4.yaml dosyasındaki model kaydını günceller.

use super::*;

pub(super) fn sanitize_yaml_scalar(s: &str) -> String {
    s.chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '\0')
        .collect::<String>()
        .trim()
        .to_string()
}

#[allow(clippy::too_many_arguments)]
pub(in super::super) fn update_model_in_yaml(
    yaml_path: &Path,
    model_id: &str,
    activate: bool,
    max_tokens: Option<&str>,
    ctx_size: Option<&str>,
    temp: Option<&str>,
    top_p: Option<&str>,
    top_k: Option<&str>,
    reasoning_effort: Option<&str>,
) -> Result<(), String> {
    let raw = match fs::read_to_string(yaml_path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("YAML okunamadı: {e}")),
    };
    let model = sanitize_yaml_scalar(model_id);
    let filled = |value: Option<&str>| value.map(sanitize_yaml_scalar).filter(|v| !v.is_empty()).map(|v| yaml_quoted(&v));
    let max_tokens = filled(max_tokens);
    let mut fields: Vec<(&str, String)> = [
        ("max_tokens", max_tokens.clone()),
        ("context_size", filled(ctx_size)),
        ("temperature", filled(temp)),
        ("top_p", filled(top_p)),
        ("top_k", filled(top_k)),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some((key, value?)))
    .collect();
    if let Some(effort) = filled(reasoning_effort) {
        let level = effort.to_ascii_lowercase();
        let thinking = !matches!(level.as_str(), "off" | "none");
        fields.push(("reasoning_effort", if thinking { level } else { "off".into() }));
        fields.push(("enable_thinking", thinking.to_string()));
        fields.push(("preserve_thinking", thinking.to_string()));
    }

    let mut lines: Vec<String> = raw.lines().map(str::to_string).collect();
    let before = lines.clone();

    // 1. Modelin kaydındaki alanlar; `strata-<klasör>` kimliği klasör adıyla yazılmış kayda da uyar.
    let wanted = model.to_ascii_lowercase();
    let folder = wanted.strip_prefix("strata-").filter(|f| !f.is_empty());
    let is_wanted = |key: &str| key.eq_ignore_ascii_case(&wanted) || folder.is_some_and(|f| key.eq_ignore_ascii_case(f));
    let models = yaml_children(&lines, "models")?;
    let target = models.iter().flatten().find(|(_, key, _)| is_wanted(key)).cloned();
    if let Some((header, _, end)) = target {
        let mut missing_max_tokens = max_tokens.as_ref();
        for line in &mut lines[header + 1..end] {
            let Some((indent, key)) = yaml_key(line) else { continue };
            if let Some((_, value)) = fields.iter().find(|(field, _)| *field == key) {
                *line = format!("{}{key}: {value}", " ".repeat(indent));
            }
            if key == "max_tokens" {
                missing_max_tokens = None;
            }
        }
        // Yanıt sınırını sohbet yalnızca bu dosyadan okur; alan yoksa ayar kaydedilmemiş olurdu.
        if let Some(value) = missing_max_tokens {
            let indent = lines[header + 1..end].iter().find_map(|l| yaml_key(l)).map_or(yaml_indent(&lines[header]) + 2, |(indent, _)| indent);
            lines.insert(header + 1, format!("{}max_tokens: {value}", " ".repeat(indent)));
        }
    } else if let Some(value) = max_tokens.filter(|_| !model.is_empty()) {
        let indent = models.iter().flatten().next().map_or(2, |(line, _, _)| yaml_indent(&lines[*line]));
        let at = yaml_section(&mut lines, "models");
        let pad = " ".repeat(indent);
        lines.splice(at..at, [format!("{pad}{}:", yaml_quoted(&model)), format!("{pad}{pad}max_tokens: {value}")]);
    }

    // 2. Etkin model, ilk ajanın modelidir.
    if activate && !model.is_empty() {
        set_active_model(&mut lines, &model)?;
    }

    if lines != before {
        let eol = if raw.contains("\r\n") { "\r\n" } else { "\n" };
        let mut out = lines.join(eol);
        if raw.is_empty() || raw.ends_with('\n') {
            out.push_str(eol);
        }
        // Bozuk dosya yazılırsa uygulama bütün ayarları varsayılana döndürürdü.
        if let Err(e) = minus_core::ModelConfig::parse(&out)
            && minus_core::ModelConfig::parse(&raw).is_ok()
        {
            return Err(format!("qwen4.yaml bu ayarla bozulacağı için yazılmadı: {e}"));
        }
        write_atomic(yaml_path, out.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Etkin model, ilk ajanın modelidir.
fn set_active_model(lines: &mut Vec<String>, model: &str) -> Result<(), String> {
    let value = yaml_quoted(model);
    let agents = yaml_children(lines, "agents")?;
    if let Some((header, _, end)) = agents.into_iter().flatten().next() {
        let current = (header + 1..end).find(|&i| yaml_key(&lines[i]).is_some_and(|(_, key)| key == "model"));
        match current {
            Some(i) => lines[i] = format!("{}model: {value}", " ".repeat(yaml_indent(&lines[i]))),
            None => {
                let indent = lines[header + 1..end].iter().find_map(|l| yaml_key(l)).map_or(yaml_indent(&lines[header]) + 2, |(indent, _)| indent);
                lines.insert(header + 1, format!("{}model: {value}", " ".repeat(indent)));
            }
        }
    } else {
        let at = yaml_section(lines, "agents");
        lines.splice(at..at, ["  minus:".to_string(), format!("    model: {value}")]);
    }
    Ok(())
}

pub(super) fn yaml_indent(line: &str) -> usize {
    line.bytes().take_while(|&b| b == b' ').count()
}

/// `  "ad": # not` satırının girintisi ve tırnaksız anahtarı.
pub(super) fn yaml_key(line: &str) -> Option<(usize, String)> {
    let text = line.trim_start_matches('\u{feff}').trim();
    if text.is_empty() || text.starts_with(['#', '-']) {
        return None;
    }
    let (key, rest) = match text.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        Some(quote) => text[1..].split_once(quote)?,
        None => match text.find(": ") {
            Some(i) => (&text[..i], &text[i..]),
            None => (text.strip_suffix(':')?, ":"),
        },
    };
    rest.trim_start().starts_with(':').then(|| (yaml_indent(line.trim_start_matches('\u{feff}')), key.trim().to_string()))
}

/// Üst düzey bölümün doğrudan alt kayıtları: başlık satırı, ad, kaydın bittiği satır. Bölüm yoksa `None`.
#[allow(clippy::type_complexity)]
pub(super) fn yaml_children(lines: &[String], section: &str) -> Result<Option<Vec<(usize, String, usize)>>, String> {
    let Some(start) = lines.iter().position(|l| yaml_key(l) == Some((0, section.to_string()))) else {
        return Ok(None);
    };
    let inline = lines[start].split_once(':').map_or("", |(_, rest)| rest.split(" #").next().unwrap_or("").trim());
    if !inline.is_empty() && !inline.starts_with('#') {
        return Err(format!("qwen4.yaml içindeki '{section}' tek satırda yazılmış; ayar eklenebilmesi için satırlara ayırın."));
    }
    let filled = |l: &String| !l.trim().is_empty() && !l.trim_start().starts_with('#');
    let end = (start + 1..lines.len()).find(|&i| filled(&lines[i]) && yaml_indent(&lines[i]) == 0).unwrap_or(lines.len());
    let indent = lines[start + 1..end].iter().find(|l| filled(l)).map_or(0, |l| yaml_indent(l));
    let heads: Vec<(usize, String)> =
        (start + 1..end).filter_map(|i| yaml_key(&lines[i]).filter(|(at, _)| *at == indent).map(|(_, key)| (i, key))).collect();
    let ends: Vec<usize> = heads.iter().skip(1).map(|(i, _)| *i).chain([end]).collect();
    Ok(Some(heads.into_iter().zip(ends).map(|((i, key), end)| (i, key, end)).collect()))
}

/// Üst düzey bölümün ilk satırının yeri; bölüm yoksa sona eklenir.
pub(super) fn yaml_section(lines: &mut Vec<String>, section: &str) -> usize {
    if let Some(i) = lines.iter().position(|l| yaml_key(l) == Some((0, section.to_string()))) {
        return i + 1;
    }
    lines.push(format!("{section}:"));
    lines.len()
}

/// Özel karakter taşıyan adı YAML'ın da okuduğu JSON tırnağına alır.
pub(super) fn yaml_quoted(value: &str) -> String {
    let plain = value.starts_with(|c: char| c.is_alphanumeric() || c == '-') && value.chars().all(|c| c.is_alphanumeric() || "-_./ ".contains(c));
    if plain { value.to_string() } else { json!(value).to_string() }
}
