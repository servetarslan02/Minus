//! `qwen4.yaml`: hangi ajan hangi modelle, hangi sınırlarla çalışıyor.

use crate::parse_ini_sections;
use indexmap::IndexMap;
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::{fs, path::Path};

const DEFAULT_MODEL: &str = "qwen4-35b-a3b-gsq-rco-iq3_xxs-abliterated";
const DEFAULT_AGENT: &str = "minus";
const DEFAULT_CONTEXT: u64 = 262_144;
const DEFAULT_COMPACTION: u64 = 95;
const DEFAULT_ITERATIONS: usize = 150;

/// Bölümler dosyadaki sırayı korur: çalışan ajan ilk yazılan ajandır.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ModelConfig {
    #[serde(default, deserialize_with = "section")]
    pub models: IndexMap<String, Value>,
    #[serde(default, deserialize_with = "section")]
    pub agents: IndexMap<String, Value>,
}

/// Altı boş bırakılmış bölüm (`models:`) boş tablodur.
fn section<'de, D: Deserializer<'de>>(de: D) -> Result<IndexMap<String, Value>, D::Error> {
    Ok(Option::deserialize(de)?.unwrap_or_default())
}

impl ModelConfig {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let raw = raw.strip_prefix('\u{FEFF}').unwrap_or(raw);
        if raw.trim().is_empty() {
            return Ok(Self::default());
        }
        serde_saphyr::from_str(raw).map_err(|e| e.to_string())
    }

    /// Dosya yoksa veya bozuksa varsayılanlar geçerlidir; bozukluk günlüğe yazılır.
    pub fn load(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        Self::parse(&raw).unwrap_or_else(|e| {
            eprintln!("[model-config] {} okunamadı: {e}", path.display());
            Self::default()
        })
    }

    pub fn active_agent(&self) -> &str {
        self.agents.first().map_or(DEFAULT_AGENT, |(name, _)| name)
    }

    pub fn active_model(&self) -> &str {
        self.agents
            .first()
            .and_then(|(_, agent)| agent.get("model")?.as_str())
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .unwrap_or(DEFAULT_MODEL)
    }

    /// Modele uyan kayıtlar, en iyi eşleşme önde: tam ad, `strata-` öneki atılmış tam ad, ön ek.
    fn matches(&self, model: &str) -> Vec<(u8, &str, &Value)> {
        let wanted = model.trim().to_ascii_lowercase();
        let bare = wanted.strip_prefix("strata-").unwrap_or(&wanted).to_string();
        let mut ranked: Vec<(u8, &str, &Value)> = self
            .models
            .iter()
            .filter_map(|(name, entry)| {
                let low = name.to_ascii_lowercase();
                let rank = if low == wanted {
                    0
                } else if low == bare {
                    1
                } else if !bare.is_empty() && low.starts_with(&bare) {
                    2
                } else {
                    return None;
                };
                Some((rank, name.as_str(), entry))
            })
            .collect();
        ranked.sort_by_key(|(rank, ..)| *rank);
        ranked
    }

    fn entries(&self, model: &str) -> impl Iterator<Item = &Value> {
        self.matches(model).into_iter().map(|(.., entry)| entry)
    }

    /// Modelin ayarlarının yazılacağı kayıt: eşiği taşıyan ilk kayıt, yoksa en iyi eşleşen.
    fn entry_name(&self, model: &str) -> Option<&str> {
        let found = self.matches(model);
        let holder = found.iter().find(|(.., entry)| find_field(entry, "compaction_threshold").is_some());
        holder.or(found.first().filter(|(rank, ..)| *rank < 2)).map(|(_, name, _)| *name)
    }

    /// Modelin kaydındaki alan; `provider_opts` gibi alt tabloların içinde de aranır.
    pub fn model_field(&self, model: &str, field: &str) -> Option<&Value> {
        self.entries(model).find_map(|entry| find_field(entry, field))
    }

    pub fn context_size(&self, model: &str) -> Option<u64> {
        self.model_field(model, "context_size").and_then(as_u64).filter(|&n| n > 0)
    }

    pub fn max_tokens(&self, model: &str) -> Option<u64> {
        self.model_field(model, "max_tokens").and_then(as_u64).filter(|&n| n > 0)
    }

    /// Sıkıştırmanın başladığı doluluk yüzdesi. `0.95` ve `95` aynı şeydir.
    pub fn compaction_threshold(&self, model: &str) -> u64 {
        self.model_field(model, "compaction_threshold")
            .and_then(as_f64)
            .filter(|n| n.is_finite() && *n > 0.0)
            .map_or(DEFAULT_COMPACTION, |n| {
                let percent = if n <= 1.0 { n * 100.0 } else { n };
                (percent.round() as u64).clamp(50, 98)
            })
    }

    pub fn reasoning_effort(&self, model: &str) -> Option<String> {
        match self.model_field(model, "reasoning_effort")? {
            // YAML'da tırnaksız `off` mantıksal değerdir.
            Value::Bool(false) => Some("off".into()),
            Value::String(level) => match level.trim().to_ascii_lowercase().as_str() {
                "off" | "none" => Some("off".into()),
                level @ ("low" | "medium" | "high" | "xhigh") => Some(level.into()),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn max_iterations(&self) -> usize {
        self.agents
            .values()
            .find_map(|agent| as_u64(agent.get("max_iterations")?).filter(|&n| n > 0))
            .map_or(DEFAULT_ITERATIONS, |n| n.clamp(8, 300) as usize)
    }

    /// Modelin sağlayıcısı (`strata`, `yerel`, `cloud`...).
    pub fn provider(&self, model: &str) -> Option<&str> {
        self.entries(model).find_map(|entry| entry.get("provider")?.as_str())
    }
}

/// Modelin özetleme eşiğini (yüzde, 50-98) `qwen4.yaml` içine yazar; dosyanın öteki satırlarına dokunmaz.
/// Yazılacak metin önce okunup denenir, dosyayı bozacaksa hiçbir şey yazılmaz.
pub fn write_compaction_threshold(path: &Path, model: &str, percent: u64) -> Result<(), String> {
    let model = model.trim();
    if model.is_empty() || model.contains(['\n', '\r']) {
        return Err("Model adı geçersiz.".into());
    }
    if !(50..=98).contains(&percent) {
        return Err("Özetleme eşiği 50 ile 98 arasında olmalı.".into());
    }
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("qwen4.yaml okunamadı: {e}")),
    };
    let next = with_compaction_threshold(&raw, model, percent)?;
    crate::write_atomic(path, next.as_bytes()).map_err(|e| format!("qwen4.yaml yazılamadı: {e}"))
}

fn with_compaction_threshold(raw: &str, model: &str, percent: u64) -> Result<String, String> {
    const FIELD: &str = "compaction_threshold";
    let config = ModelConfig::parse(raw).map_err(|e| format!("qwen4.yaml okunamadı: {e}"))?;
    let eol = if raw.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = raw.lines().map(str::to_string).collect();
    let indent = |line: &str| line.len() - line.trim_start_matches(' ').len();
    let blank = |line: &str| line.trim().is_empty() || line.trim_start().starts_with('#');
    // Satırdaki anahtar, tırnakları atılmış hâliyle.
    let key = |line: &str| -> Option<String> {
        let t = line.trim_start_matches('\u{FEFF}').trim_start();
        match t.chars().next()? {
            q @ ('"' | '\'') => t[1..].split_once(q).filter(|(_, rest)| rest.trim_start().starts_with(':')).map(|(k, _)| k.to_string()),
            _ => t.split_once(':').filter(|(_, rest)| rest.is_empty() || rest.starts_with(' ')).map(|(k, _)| k.trim().to_string()),
        }
    };
    let block_end = |lines: &[String], at: usize| {
        let own = indent(&lines[at]);
        (at + 1..lines.len()).find(|&i| !blank(&lines[i]) && indent(&lines[i]) <= own).unwrap_or(lines.len())
    };
    let value = format!("0.{percent:02}");

    let section = lines.iter().position(|l| !blank(l) && indent(l) == 0 && key(l).as_deref() == Some("models"));
    let entry = section.and_then(|start| {
        let name = config.entry_name(model)?;
        (start + 1..block_end(&lines, start)).find(|&i| !blank(&lines[i]) && key(&lines[i]).as_deref() == Some(name))
    });
    match (entry, section) {
        (Some(at), _) => {
            let end = block_end(&lines, at);
            if let Some(i) = (at + 1..end).find(|&i| !blank(&lines[i]) && key(&lines[i]).as_deref() == Some(FIELD)) {
                let note = lines[i].find(" #").map_or(String::new(), |n| lines[i][n..].to_string());
                lines[i] = format!("{}{FIELD}: {value}{note}", " ".repeat(indent(&lines[i])));
            } else {
                let pad = (at + 1..end).find(|&i| !blank(&lines[i])).map_or(indent(&lines[at]) + 2, |i| indent(&lines[i]));
                lines.insert(at + 1, format!("{}{FIELD}: {value}", " ".repeat(pad)));
            }
        }
        (None, section) => {
            let at = section.map_or_else(
                || {
                    lines.push("models:".into());
                    lines.len()
                },
                |start| start + 1,
            );
            let pad = (at..lines.len()).find(|&i| !blank(&lines[i])).map(|i| indent(&lines[i])).filter(|&n| n > 0).unwrap_or(2);
            let name = Value::String(model.into());
            lines.splice(at..at, [format!("{}{name}:", " ".repeat(pad)), format!("{}{FIELD}: {value}", " ".repeat(pad + 2))]);
        }
    }
    let next = lines.join(eol) + eol;
    match ModelConfig::parse(&next) {
        Ok(read) if read.compaction_threshold(model) == percent && read.models.len() >= config.models.len() && read.agents == config.agents => Ok(next),
        _ => Err("qwen4.yaml bu ayarla bozulacağı için yazılmadı. Dosyayı Sistem bölümünden elle düzenleyebilirsin.".into()),
    }
}

/// Alanı kaydın kendisinde, yoksa alt tablolarında arar.
pub fn find_field<'a>(node: &'a Value, field: &str) -> Option<&'a Value> {
    match node {
        Value::Object(map) => map
            .get(field)
            .filter(|v| !v.is_null())
            .or_else(|| map.values().find_map(|child| find_field(child, field))),
        Value::Array(items) => items.iter().find_map(|child| find_field(child, field)),
        _ => None,
    }
}

fn as_f64(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_str()?.trim().parse().ok())
}

fn as_u64(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.trim().parse().ok())
}

/// Etkin `(model, ajan, bağlam)`. Bağlam YAML'da yoksa yanındaki `modeller.ini`'den gelir.
pub fn read_active_model_from_yaml(path: &Path) -> (String, String, u64) {
    let config = ModelConfig::load(path);
    let model = config.active_model();
    let context = config.context_size(model).or_else(|| {
        let ini = parse_ini_sections(&fs::read_to_string(path.with_file_name("modeller.ini")).ok()?);
        [model, "*"].iter().find_map(|section| ini.get(*section)?.get("ctx-size")?.parse().ok())
    });
    (model.into(), config.active_agent().into(), context.unwrap_or(DEFAULT_CONTEXT))
}

pub fn read_compaction_threshold_from_yaml(path: &Path, model: &str) -> u64 {
    ModelConfig::load(path).compaction_threshold(model)
}

pub fn read_max_tokens_from_yaml(path: &Path, model: &str) -> Option<u64> {
    ModelConfig::load(path).max_tokens(model)
}

pub fn read_reasoning_effort_from_yaml(path: &Path, model: &str) -> Option<String> {
    ModelConfig::load(path).reasoning_effort(model)
}

pub fn read_max_iterations_from_yaml(path: &Path) -> usize {
    ModelConfig::load(path).max_iterations()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compaction_threshold_is_written_without_touching_the_rest() {
        let write = |raw: &str, model: &str| with_compaction_threshold(raw, model, 80).unwrap();
        // Var olan satır yerinde değişir, yorumu ve satır sonları korunur.
        let out = write(&SAMPLE.replace('\n', "\r\n"), "strata-qwen4-foo");
        assert_eq!(out.matches("\r\n").count(), out.matches('\n').count());
        assert!(out.contains("    compaction_threshold: 0.80 # %92"));
        assert_eq!(out.replace("0.80 # %92", "0.92 # %92").replace("\r\n", "\n").trim(), SAMPLE.trim());
        // Kaydı olup eşiği olmayan, hiç kaydı olmayan ve adı tırnak isteyen model; boş dosya.
        for (raw, model) in [(SAMPLE, "qwen4-foo-bar"), (SAMPLE, "yeni: #model"), ("", "m"), ("models:\nagents:\n  a:\n    model: m\n", "m")] {
            let out = write(raw, model);
            let read = ModelConfig::parse(&out).unwrap();
            assert_eq!(read.compaction_threshold(model), 80, "{model}");
            assert_eq!(read.agents, ModelConfig::parse(raw).unwrap().agents);
        }
        assert_eq!(ModelConfig::parse(&write(SAMPLE, "qwen4-foo-bar")).unwrap().max_tokens("qwen4-foo-bar"), Some(1111));
        // Satır satır yazılmamış dosya bozulmaz, hata döner.
        assert!(with_compaction_threshold("models: {m: {max_tokens: 5}}\n", "m", 80).is_err());
        assert!(with_compaction_threshold(": [bozuk", "m", 80).is_err());
    }

    const SAMPLE: &str = r#"
models:
  "qwen4-foo-bar":
    max_tokens: 1111
  qwen4-foo: # yorum
    provider: strata
    max_tokens: 8192
    compaction_threshold: 0.92 # %92
    provider_opts:
      context_size: 131072
      stream_idle_timeout: 30m
      extra_body:
        chat_template_kwargs:
          reasoning_effort: off
  "model#v2":
    compaction_threshold: 85
    reasoning_effort: HIGH
agents:
  zeta:
    model: strata-qwen4-foo
    max_iterations: 999
  alfa:
    model: "model#v2"
bilinmeyen_bolum:
"#;

    #[test]
    fn first_agent_in_file_order_is_active() {
        let c = ModelConfig::parse(SAMPLE).unwrap();
        assert_eq!((c.active_agent(), c.active_model()), ("zeta", "strata-qwen4-foo"));
        assert_eq!(c.max_iterations(), 300);
        let no_model = ModelConfig::parse("agents:\n  a:\n    temp: 1\n  b:\n    model: sizmasin\n").unwrap();
        assert_eq!((no_model.active_agent(), no_model.active_model()), ("a", DEFAULT_MODEL));
    }

    #[test]
    fn fields_match_the_closest_model_at_any_depth() {
        let c = ModelConfig::parse(SAMPLE).unwrap();
        for name in ["qwen4-foo", "strata-qwen4-foo", "STRATA-QWEN4-FOO"] {
            assert_eq!(c.max_tokens(name), Some(8192));
            assert_eq!(c.context_size(name), Some(131_072));
            assert_eq!(c.compaction_threshold(name), 92);
            assert_eq!(c.reasoning_effort(name).as_deref(), Some("off"));
            assert_eq!(c.provider(name), Some("strata"));
        }
        assert_eq!(c.max_tokens("qwen4-foo-b"), Some(1111), "ön ek eşleşmesi");
        assert_eq!(c.reasoning_effort("model#v2").as_deref(), Some("high"));
        assert_eq!((c.max_tokens("yok"), c.compaction_threshold("yok")), (None, DEFAULT_COMPACTION));
        assert_eq!(c.reasoning_effort("yok"), None);
    }

    #[test]
    fn empty_missing_and_broken_files_fall_back_to_defaults() {
        assert_eq!(ModelConfig::parse("\u{FEFF}").unwrap().active_agent(), DEFAULT_AGENT);
        assert!(ModelConfig::parse("models:\n  a: [1, 2\n").is_err());
        let missing = Path::new("yok").join("qwen4.yaml");
        assert_eq!(
            read_active_model_from_yaml(&missing),
            (DEFAULT_MODEL.into(), DEFAULT_AGENT.into(), DEFAULT_CONTEXT)
        );
        assert_eq!(read_max_iterations_from_yaml(&missing), DEFAULT_ITERATIONS);
    }

    #[test]
    fn context_falls_back_to_ini_and_shipped_template_is_valid() {
        let dir = std::env::temp_dir().join(format!("minus-model-config-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let yaml = dir.join("qwen4.yaml");
        fs::write(&yaml, "\u{FEFF}agents:\n  minus:\n    model: demo\n").unwrap();
        fs::write(dir.join("modeller.ini"), "[*]\nctx-size = 65536\n").unwrap();
        assert_eq!(read_active_model_from_yaml(&yaml), ("demo".into(), "minus".into(), 65536));
        let _ = fs::remove_dir_all(&dir);

        let shipped = include_str!("../../../../data/qwen4.example.yaml");
        let c = ModelConfig::parse(shipped).unwrap();
        assert!(c.models.contains_key(c.active_model()));
        assert_eq!(c.provider(c.active_model()), Some("strata"));
    }
}
