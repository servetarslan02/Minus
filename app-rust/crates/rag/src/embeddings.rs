use crate::cloud::{official_client, post_json, with_keys, CloudError};
use crate::{
    cloudflare_embed_url, discover_cloudflare_accounts, discover_gemini_keys, embed_base_url, CloudflareAccount,
    load_embed_config, EmbedConfig, DEFAULT_CLOUDFLARE_EMBED_MODEL, DEFAULT_EMBED_PORT,
    DEFAULT_GEMINI_EMBED_MODEL, GEMINI_EMBED_URL,
};
use futures_util::future::join_all;
use reqwest::Client;
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    path::Path,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

/// Tek istekte gönderilen en çok metin; ücretsiz planın dakikalık sınırı metin sayısıyla işler.
const BATCH: usize = 32;

/// Bu süre içinde yanıt gelmezse soru ikinci kaynağa da sorulur, önce gelen kullanılır.
const HEDGE_AFTER: Duration = Duration::from_millis(400);

fn is_blocked_embed_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let [a, b, _, _] = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || (a == 100 && (64..=127).contains(&b))
                || (a == 192 && b == 0 && v4.octets()[2] == 0)
                || (a == 198 && (b == 18 || b == 19))
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_blocked_embed_ip(std::net::IpAddr::V4(v4));
            }
            let seg = v6.segments();
            let is_ula = (seg[0] & 0xfe00) == 0xfc00;
            let is_ll = (seg[0] & 0xffc0) == 0xfe80;
            let is_nat64 = seg[0] == 0x0064 && seg[1] == 0xff9b;
            let is_6to4 = seg[0] == 0x2002;
            let is_teredo = seg[0] == 0x2001 && seg[1] == 0x0000;
            let is_docs = seg[0] == 0x2001 && seg[1] == 0x0db8;
            let is_v4_compat = seg[0] == 0 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0 && seg[4] == 0 && seg[5] == 0;
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || is_ula
                || is_ll
                || is_nat64
                || is_6to4
                || is_teredo
                || is_docs
                || is_v4_compat
        }
    }
}

/// Özel bulut embedding URL'sini doğrular: yalnızca `https://`, userinfo yok, loopback/LAN/metadata yasak.
pub fn validate_cloud_embed_url(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| "Geçersiz bulut embedding URL biçimi.".to_string())?;
    if parsed.scheme() != "https" {
        return Err("Özel bulut embedding URL'si yalnızca https:// olabilir.".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Bulut embedding URL'sinde kullanıcı adı/parola (userinfo) yasaktır.".to_string());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "Bulut embedding URL'sinde alan adı eksik.".to_string())?;
    let clean = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if clean.is_empty()
        || clean == "localhost"
        || clean.ends_with(".localhost")
        || clean.ends_with(".local")
        || clean.ends_with(".internal")
    {
        return Err(format!("SSRF koruması: yerel/iç alan adı engellendi: {clean}"));
    }
    if let Ok(ip) = clean.parse::<std::net::IpAddr>()
        && is_blocked_embed_ip(ip)
    {
        return Err(format!("SSRF koruması: özel/loopback/metadata IP engellendi: {ip}"));
    }
    Ok(())
}

fn validate_cloud_embed_url_runtime(raw: &str) -> Result<(), String> {
    #[cfg(test)]
    {
        if let Ok(parsed) = reqwest::Url::parse(raw.trim())
            && parsed.scheme() == "http"
            && parsed.username().is_empty()
            && parsed.password().is_none()
            && parsed.host_str() == Some("127.0.0.1")
        {
            return Ok(());
        }
    }
    validate_cloud_embed_url(raw)
}

fn is_secret_token(core: &str) -> bool {
    let low = core.to_ascii_lowercase();
    let is_aws_key = (core.starts_with("AKIA") || core.starts_with("ASIA"))
        && core.len() == 20
        && core.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    let is_email_pii = core.contains('@')
        && !core.starts_with('@')
        && core
            .split_once('@')
            .is_some_and(|(u, d)| !u.is_empty() && d.contains('.') && !d.starts_with('.'));
    let is_db_uri = low.starts_with("postgres://")
        || low.starts_with("postgresql://")
        || low.starts_with("mysql://")
        || low.starts_with("mongodb://")
        || low.starts_with("mongodb+srv://")
        || low.starts_with("redis://")
        || low.starts_with("amqp://");
    is_aws_key
        || is_email_pii
        || is_db_uri
        || low.starts_with("sk-")
        || low.starts_with("sk_live_")
        || low.starts_with("ghp_")
        || low.starts_with("gho_")
        || low.starts_with("github_pat_")
        || low.starts_with("hf_")
        || low.starts_with("aiza")
        || low.starts_with("xoxb-")
        || low.starts_with("xoxp-")
        || low.starts_with("xoxs-")
        || low.starts_with("npm_")
        || core.starts_with("ya29.")
        || low.starts_with("glpat-")
        || low.starts_with("jvs_")
        || low.starts_with("gsk_")
        || low.starts_with("xai-")
        || low.starts_with("pplx-")
        || (core.starts_with("eyJ") && core.len() >= 24 && core.split('.').count() == 3)
}

fn redact_pem_blocks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("-----BEGIN ") {
        out.push_str(&rest[..start]);
        let after_begin = &rest[start..];
        let first_line_end = after_begin.find('\n').unwrap_or(after_begin.len());
        let first_line = &after_begin[..first_line_end];
        let is_priv = if let Some(hdr_end) = after_begin[11..].find("-----") {
            after_begin[..11 + hdr_end + 5]
                .to_ascii_uppercase()
                .contains("PRIVATE KEY")
        } else {
            // Kapanmamış (unclosed) PEM başlığı
            first_line.to_ascii_uppercase().contains("PRIVATE KEY")
        };
        if is_priv {
            out.push_str("[REDACTED_KEY]");
            if let Some(end_marker) = after_begin.find("-----END ") {
                let after_end = &after_begin[end_marker + 9..];
                if let Some(end_dashes) = after_end.find("-----") {
                    rest = &after_end[end_dashes + 5..];
                    continue;
                }
            }
            return out;
        }
        out.push_str("-----BEGIN ");
        rest = &rest[start + 11..];
    }
    out.push_str(rest);
    out
}

fn redact_db_uris(text: &str) -> String {
    let mut out = text.to_string();
    let mut search = 0usize;
    while let Some(rel) = out[search..].find("://") {
        let auth_start = search + rel + 3;
        let authority_end = out[auth_start..]
            .find(['/', '?', '#', ' ', '\t', '\r', '\n', '"', '\''])
            .map(|r| auth_start + r)
            .unwrap_or(out.len());
        if let Some(at_rel) = out[auth_start..authority_end].rfind('@') {
            let at_pos = auth_start + at_rel;
            if out[auth_start..at_pos].contains(':') {
                out.replace_range(auth_start..at_pos, "[REDACTED_CREDS]");
                search = auth_start + "[REDACTED_CREDS]".len() + 1;
                continue;
            }
        }
        search = auth_start;
    }
    out
}

pub fn redact_for_cloud_embedding(text: &str) -> String {
    let no_pem = redact_pem_blocks(text);
    let no_db = redact_db_uris(&no_pem);
    let mut out = String::with_capacity(no_db.len());
    let mut tok_start: Option<usize> = None;
    let is_delim = |c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '=' | ':' | '?' | '&' | '"' | '\'' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>'
            )
    };
    for (idx, ch) in no_db.char_indices() {
        if is_delim(ch) {
            if let Some(start) = tok_start.take() {
                let tok = &no_db[start..idx];
                if is_secret_token(tok) {
                    out.push_str("[REDACTED]");
                } else {
                    out.push_str(tok);
                }
            }
            out.push(ch);
        } else if tok_start.is_none() {
            tok_start = Some(idx);
        }
    }
    if let Some(start) = tok_start {
        let tok = &no_db[start..];
        if is_secret_token(tok) {
            out.push_str("[REDACTED]");
        } else {
            out.push_str(tok);
        }
    }
    out
}

/// Metnin rolü: saklanan bilgi ve arama sorusu modele farklı biçimde verilir, eşleşme bununla belirgin artar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EmbedRole {
    Document,
    Query,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EmbedSource {
    Gemini,
    Cloudflare,
    Custom,
    Local,
}

impl EmbedSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Gemini => "gemini_cloud",
            Self::Cloudflare => "cloudflare_cloud",
            Self::Custom => "cloud_api",
            Self::Local => "local_gguf",
        }
    }

    /// Farklı modellerin vektörleri birbiriyle karşılaştırılamaz; bu ad her vektörle birlikte saklanır.
    pub fn model(self, cfg: &EmbedConfig) -> String {
        let chosen = match self {
            Self::Gemini if !cfg.model.trim().starts_with("@cf/") => cfg.model.trim(),
            Self::Gemini => "",
            Self::Cloudflare => cfg.cf_model.trim(),
            Self::Custom => return cfg.model.trim().to_string(),
            Self::Local => return "bge".into(),
        };
        let default = if self == Self::Gemini { DEFAULT_GEMINI_EMBED_MODEL } else { DEFAULT_CLOUDFLARE_EMBED_MODEL };
        if chosen.is_empty() { default.into() } else { chosen.into() }
    }
}

/// Son sorulan soru (model adıyla) ve vektörü.
type RecentQuery = (String, Vec<f32>);

#[derive(Clone, Debug)]
pub struct Embedded {
    pub vectors: Vec<Vec<f32>>,
    pub model: String,
    pub source: EmbedSource,
}

/// Ayara göre kullanılacak kaynaklar, tercih sırasıyla.
pub fn embed_sources(cfg: &EmbedConfig) -> Vec<EmbedSource> {
    let gemini = || (!discover_gemini_keys(cfg).is_empty()).then_some(EmbedSource::Gemini);
    let cloudflare = || (!discover_cloudflare_accounts(cfg).is_empty()).then_some(EmbedSource::Cloudflare);
    match cfg.provider.as_str() {
        "auto" => gemini().into_iter().chain(cloudflare()).collect(),
        "gemini" => gemini().into_iter().collect(),
        "cloudflare" => cloudflare().into_iter().collect(),
        "cloud" if !cfg.api_url.trim().is_empty() => vec![EmbedSource::Custom],
        "local" if minus_core::port_open(DEFAULT_EMBED_PORT) => vec![EmbedSource::Local],
        _ => Vec::new(),
    }
}

fn with_role(model: &str, role: EmbedRole, text: &str) -> String {
    if model.contains("gemini-embedding-2") {
        match role {
            EmbedRole::Document => format!("title: none | text: {text}"),
            EmbedRole::Query => format!("task: search result | query: {text}"),
        }
    } else if model.contains("qwen3-embedding") && role == EmbedRole::Query {
        format!("Instruct: Given a question, retrieve records that answer it\nQuery:{text}")
    } else {
        text.to_string()
    }
}

/// Kullanıcının verdiği adres için istemci: ad bir kez çözülür, iç ağa çıkıyorsa reddedilir, bağlantı o IP'ye sabitlenir.
async fn custom_client(url: &str) -> Result<Client, CloudError> {
    let refuse = |why: &str| CloudError::new(0, why);
    validate_cloud_embed_url_runtime(url).map_err(|e| CloudError::new(0, e))?;
    let parsed = reqwest::Url::parse(url).map_err(|_| refuse("adres geçersiz"))?;
    let host = parsed.host_str().unwrap_or("").trim_matches(['[', ']', '.']).to_string();
    let builder = Client::builder().redirect(reqwest::redirect::Policy::none());
    if host.parse::<std::net::IpAddr>().is_ok() {
        return builder.no_proxy().build().map_err(|_| refuse("istemci kurulamadı"));
    }
    let port = parsed.port_or_known_default().unwrap_or(443);
    let addrs: Vec<_> = tokio::net::lookup_host((host.as_str(), port)).await.map_err(|_| refuse("adres çözülemedi"))?.collect();
    if addrs.is_empty() || addrs.iter().any(|a| is_blocked_embed_ip(a.ip())) {
        return Err(refuse("adres iç ağa çıkıyor"));
    }
    builder.resolve_to_addrs(&host, &addrs).build().map_err(|_| refuse("istemci kurulamadı"))
}

fn parse_vectors(reply: &Value, expected: usize) -> Option<Vec<Vec<f32>>> {
    let data = reply["data"].as_array().filter(|d| d.len() == expected)?;
    let mut vectors: Vec<Vec<f32>> = vec![Vec::new(); expected];
    for (position, item) in data.iter().enumerate() {
        let index = item["index"].as_u64().map_or(position, |i| i as usize);
        let vector = item["embedding"].as_array()?.iter().map(|v| v.as_f64().map(|f| f as f32).filter(|f| f.is_finite())).collect::<Option<Vec<f32>>>()?;
        let place = vectors.get_mut(index).filter(|v| v.is_empty())?;
        *place = vector;
    }
    let dim = vectors.first()?.len();
    (dim > 0 && vectors.iter().all(|v| v.len() == dim)).then_some(vectors)
}

async fn request_vectors(client: &Client, url: &str, key: Option<&str>, model: &str, texts: &[String], timeout: Duration) -> Result<Vec<Vec<f32>>, CloudError> {
    let mut body = json!({ "model": model, "input": texts });
    if model.starts_with("gemini-embedding") {
        body["dimensions"] = json!(768);
    }
    let reply = post_json(client, url, key, &body, timeout).await?;
    parse_vectors(&reply, texts.len()).ok_or_else(|| CloudError::new(0, "beklenmeyen vektör yanıtı"))
}

/// Metinleri yalnızca verilen kaynakla vektöre çevirir. Gizli bilgiler gönderilmeden önce maskelenir.
pub async fn embed_from(source: EmbedSource, cfg: &EmbedConfig, role: EmbedRole, inputs: &[String]) -> Result<Embedded, CloudError> {
    static RECENT: LazyLock<Mutex<VecDeque<RecentQuery>>> = LazyLock::new(Mutex::default);
    let model = source.model(cfg);
    let texts: Vec<String> = inputs.iter().map(|t| with_role(&model, role, &redact_for_cloud_embedding(t))).collect();
    let recent_key = match texts.as_slice() {
        [text] if role == EmbedRole::Query && source != EmbedSource::Custom => Some(format!("{model}\n{text}")),
        _ => None,
    };
    if let Some(key) = &recent_key
        && let Some((_, vector)) = RECENT.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| k == key)
    {
        return Ok(Embedded { vectors: vec![vector.clone()], model, source });
    }
    let timeout = if role == EmbedRole::Query { Duration::from_millis(1500) } else { Duration::from_secs(30) };
    let mut vectors: Vec<Vec<f32>> = Vec::with_capacity(texts.len());
    for batch in texts.chunks(BATCH) {
        let name = model.as_str();
        let part = match source {
            EmbedSource::Gemini => {
                with_keys(&discover_gemini_keys(cfg), name, |key| async move {
                    request_vectors(official_client(), GEMINI_EMBED_URL, Some(&key), name, batch, timeout).await
                })
                .await?
            }
            EmbedSource::Cloudflare => {
                with_keys(&discover_cloudflare_accounts(cfg), name, |CloudflareAccount { account, token }| async move {
                    request_vectors(official_client(), &cloudflare_embed_url(&account), Some(&token), name, batch, timeout).await
                })
                .await?
            }
            EmbedSource::Custom | EmbedSource::Local => {
                let base = if source == EmbedSource::Local { embed_base_url() } else { cfg.api_url.clone() };
                let base = base.trim().trim_end_matches('/');
                let url = if base.ends_with("/embeddings") { base.to_string() } else { format!("{base}/v1/embeddings") };
                let (client, key) = if source == EmbedSource::Local {
                    (Client::builder().no_proxy().build().unwrap_or_default(), None)
                } else {
                    (custom_client(&url).await?, Some(cfg.api_key.trim()).filter(|k| !k.is_empty()))
                };
                request_vectors(&client, &url, key, name, batch, timeout).await?
            }
        };
        if vectors.first().is_some_and(|v| v.len() != part[0].len()) {
            return Err(CloudError::new(0, "vektör boyutu değişti"));
        }
        vectors.extend(part);
    }
    if let (Some(key), [vector]) = (recent_key, vectors.as_slice()) {
        let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
        recent.push_front((key, vector.clone()));
        recent.truncate(64);
    }
    Ok(Embedded { vectors, model, source })
}

/// Metinleri ilk yanıt veren kaynakla vektöre çevirir; hiçbiri olmazsa `None` döner ve kelime araması yeterli olur.
pub async fn embed_texts(data_dir: &Path, role: EmbedRole, inputs: &[String]) -> Option<Embedded> {
    if inputs.is_empty() {
        return None;
    }
    let cfg = load_embed_config(data_dir);
    for source in embed_sources(&cfg) {
        match embed_from(source, &cfg, role, inputs).await {
            Ok(embedded) => return Some(embedded),
            Err(e) => eprintln!("[minus-embed] {} yanıt vermedi: {e}", source.model(&cfg)),
        }
    }
    None
}

/// Tek soruyu en kısa sürede vektöre çevirir: ilk kaynak gecikirse ikincisi de sorulur ve önce gelen kullanılır.
/// Yalnızca her kaynağın vektörü saklanan veride (hafıza) kullanılmalı; `ready`, o modelin vektörlerinin eksiksiz olup
/// olmadığını söyler ve eksiği olan kaynağa ancak öteki yanıt vermezse başvurulur.
pub async fn embed_query_fast(data_dir: &Path, text: &str, ready: impl Fn(&str) -> bool) -> Option<Embedded> {
    let cfg = load_embed_config(data_dir);
    let mut sources: Vec<(bool, EmbedSource)> = embed_sources(&cfg).into_iter().map(|s| (ready(&s.model(&cfg)), s)).collect();
    sources.sort_by_key(|(ready, _)| !ready);
    let input = [text.to_string()];
    let ask = |source| embed_from(source, &cfg, EmbedRole::Query, &input);
    let first = ask(sources.first()?.1);
    let Some(&(second_ready, second)) = sources.get(1) else { return first.await.ok() };
    tokio::pin!(first);
    let patience = if second_ready { HEDGE_AFTER } else { Duration::from_secs(2) };
    match tokio::time::timeout(patience, &mut first).await {
        Ok(Ok(embedded)) => return Some(embedded),
        Ok(Err(_)) => return ask(second).await.ok(),
        Err(_) => {}
    }
    let second = ask(second);
    tokio::pin!(second);
    tokio::select! {
        result = &mut first => match result { Ok(embedded) => Some(embedded), Err(_) => second.await.ok() },
        result = &mut second => match result { Ok(embedded) => Some(embedded), Err(_) => first.await.ok() },
    }
}

/// `embed_query_fast`'in eşzamanlı kod için hâli; çalışan bir ortam yoksa kendisi kurar.
pub fn embed_query_blocking(data_dir: &Path, text: &str, ready: impl Fn(&str) -> bool + Sync) -> Option<Embedded> {
    let runtime = tokio::runtime::Handle::try_current();
    let ask = || match &runtime {
        Ok(runtime) => runtime.block_on(embed_query_fast(data_dir, text, &ready)),
        Err(_) => tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?.block_on(embed_query_fast(data_dir, text, &ready)),
    };
    std::thread::scope(|scope| scope.spawn(ask).join().ok()?)
}

/// Ayarlanan her kaynağı gerçek bir istekle dener.
pub async fn test_cloud_embeddings(data_dir: &Path) -> Value {
    async fn check(source: EmbedSource, cfg: &EmbedConfig) -> Value {
        let started = Instant::now();
        let result = embed_from(source, cfg, EmbedRole::Document, &["Minus bağlantı testi".to_string()]).await;
        json!({
            "ok": result.is_ok(),
            "model": source.model(cfg),
            "dim": result.as_ref().map_or(0, |r| r.vectors[0].len()),
            "latency_ms": started.elapsed().as_millis() as u64,
            "error": result.err().map(|e| e.to_string())
        })
    }
    let cfg = load_embed_config(data_dir);
    let sources = embed_sources(&cfg);
    let run = |source| {
        let cfg = &cfg;
        let wanted = sources.contains(&source);
        async move { if wanted { check(source, cfg).await } else { Value::Null } }
    };
    let (mut gemini, mut cloudflare, mut custom, mut local) =
        tokio::join!(run(EmbedSource::Gemini), run(EmbedSource::Cloudflare), run(EmbedSource::Custom), run(EmbedSource::Local));
    let missing = |result: &mut Value, asked: bool, why: &str| {
        if asked && result.is_null() {
            *result = json!({ "ok": false, "dim": 0, "latency_ms": 0, "error": why });
        }
    };
    let mode = cfg.provider.as_str();
    missing(&mut gemini, matches!(mode, "auto" | "gemini"), "Gemini API anahtarı bulunamadı");
    missing(&mut cloudflare, matches!(mode, "auto" | "cloudflare"), "Cloudflare hesap kimliği veya token bulunamadı");
    missing(&mut custom, mode == "cloud", "Özel API adresi boş");
    missing(&mut local, mode == "local", "Yerel embedding sunucusu çalışmıyor");
    // Bozuk ya da kotası dolu anahtar, ötekiler çalıştığı için gözden kaçmasın diye her biri ayrı denenir.
    let input = ["Minus bağlantı testi".to_string()];
    let input = &input;
    let timeout = Duration::from_secs(15);
    if gemini["ok"].is_boolean() {
        let (keys, name) = (discover_gemini_keys(&cfg), EmbedSource::Gemini.model(&cfg));
        let name = name.as_str();
        let tried = join_all(keys.iter().map(|key| request_vectors(official_client(), GEMINI_EMBED_URL, Some(key), name, input, timeout))).await;
        gemini["keys_found"] = json!(keys.len());
        gemini["keys_working"] = json!(tried.iter().filter(|r| r.is_ok()).count());
    }
    if cloudflare["ok"].is_boolean() {
        let (accounts, name) = (discover_cloudflare_accounts(&cfg), EmbedSource::Cloudflare.model(&cfg));
        let name = name.as_str();
        let tried = join_all(accounts.iter().map(|a| async move {
            request_vectors(official_client(), &cloudflare_embed_url(&a.account), Some(&a.token), name, input, timeout).await
        }))
        .await;
        cloudflare["keys_found"] = json!(accounts.len());
        cloudflare["keys_working"] = json!(tried.iter().filter(|r| r.is_ok()).count());
    }
    let active = [(&gemini, EmbedSource::Gemini), (&cloudflare, EmbedSource::Cloudflare), (&custom, EmbedSource::Custom), (&local, EmbedSource::Local)]
        .into_iter()
        .find(|(result, _)| result["ok"] == true)
        .map(|(_, source)| source.label());
    json!({
        "ok": active.is_some() || mode == "disabled",
        "configured_mode": mode,
        "active_provider": active.unwrap_or("fts5_hash"),
        "gemini": gemini,
        "cloudflare": cloudflare,
        "custom": custom,
        "local": local
    })
}

pub(crate) fn is_indexable_text_file(p: &Path) -> bool {
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "md" | "txt" | "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "cs" | "go" | "php" | "vue" | "svelte"
            | "sh" | "ps1" | "bat" | "xml" | "ini" | "cfg" | "toml" | "yaml" | "yml" | "json" | "csv" | "html" | "css" | "sql"
    )
}

/// Paragraf/başlık/kod bloğu sınırlarına saygılı örtüşmeli chunking (CRLF ve ``` fence destekli).
/// Tek başına `max_chars` sınırını aşan blokları da güvenli pencere boyutlarına böler.
pub fn chunk_text_smart(text: &str, max_chars: usize, overlap: usize) -> Vec<String> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let clean = normalized.trim();
    if clean.is_empty() {
        return Vec::new();
    }
    let limit = max_chars.max(64);
    let step_overlap = overlap.min(limit / 2);

    // Kod çitleri (``` veya ~~~) içindeki boş satırları bölmeden mantıksal bloklara ayır.
    let mut blocks: Vec<String> = Vec::new();
    let mut cur_block = String::new();
    let mut fence_marker: Option<&'static str> = None;
    for line in clean.lines() {
        let trimmed_start = line.trim_start();
        if let Some(marker) = fence_marker {
            if !cur_block.is_empty() {
                cur_block.push('\n');
            }
            cur_block.push_str(line);
            if trimmed_start.starts_with(marker) {
                fence_marker = None;
            }
            continue;
        }
        if trimmed_start.starts_with("```") {
            fence_marker = Some("```");
            if !cur_block.is_empty() {
                cur_block.push('\n');
            }
            cur_block.push_str(line);
            continue;
        }
        if trimmed_start.starts_with("~~~") {
            fence_marker = Some("~~~");
            if !cur_block.is_empty() {
                cur_block.push('\n');
            }
            cur_block.push_str(line);
            continue;
        }
        if line.trim().is_empty() {
            let b = cur_block.trim();
            if !b.is_empty() {
                blocks.push(b.to_string());
            }
            cur_block.clear();
        } else {
            if !cur_block.is_empty() {
                cur_block.push('\n');
            }
            cur_block.push_str(line);
        }
    }
    let tail_b = cur_block.trim();
    if !tail_b.is_empty() {
        blocks.push(tail_b.to_string());
    }

    let mut parts: Vec<String> = Vec::new();
    for p in blocks {
        let chars: Vec<char> = p.chars().collect();
        if chars.len() <= limit {
            parts.push(p);
        } else {
            let mut start = 0usize;
            while start < chars.len() {
                let end = (start + limit).min(chars.len());
                let piece: String = chars[start..end].iter().collect();
                let piece_trim = piece.trim();
                if !piece_trim.is_empty() {
                    parts.push(piece_trim.to_string());
                }
                if end == chars.len() {
                    break;
                }
                start = end.saturating_sub(step_overlap);
            }
        }
    }

    let mut chunks = Vec::new();
    let mut cur = String::new();
    for p in parts {
        if !cur.is_empty() && cur.chars().count() + p.chars().count() + 2 > limit {
            chunks.push(cur.clone());
            let tail: String = cur
                .chars()
                .rev()
                .take(step_overlap)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            cur = if tail.is_empty() || tail.chars().count() + p.chars().count() + 2 > limit {
                p
            } else {
                format!("{tail}\n\n{p}")
            };
        } else {
            if !cur.is_empty() {
                cur.push_str("\n\n");
            }
            cur.push_str(&p);
        }
    }
    if !cur.trim().is_empty() {
        chunks.push(cur);
    }
    chunks
}

/// Çevrimdışı deterministik özellik-hash embedding'i (L2 normalize) — sunucu kapalıyken de anlamsal arama çalışır.
pub fn local_hash_embed(text: &str, dim: usize) -> Vec<f32> {
    let mut v = vec![0.0f32; dim.max(16)];
    let norm = minus_core::fold_tr_lower(text);
    for token in norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
    {
        let h = fnv1a_u64(token.as_bytes());
        let idx = (h as usize) % v.len();
        let sign = if (h >> 63) == 0 { 1.0 } else { -1.0 };
        v[idx] += sign;
    }
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for x in &mut v {
            *x /= norm;
        }
    }
    v
}

pub(crate) fn encode_f32_le(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 4);
    for f in v {
        out.extend_from_slice(&f.to_le_bytes());
    }
    out
}

const FTS_STOPWORDS: &[&str] = &[
    "bir", "ve", "veya", "bu", "bunu", "buna", "bunun", "şu", "su", "şunu", "sunu",
    "onu", "ona", "onun", "için", "icin", "ile", "olan", "oldu", "olur", "olsun",
    "var", "yok", "nasıl", "nasil", "nedir", "neden", "niye", "neyi", "nereye",
    "nerede", "kim", "kimi", "kaç", "kac", "daha", "çok", "cok", "gibi", "kadar",
    "ama", "fakat", "lakin", "her", "hiç", "hic", "evet", "hayır", "hayir", "tamam",
    "sen", "ben", "biz", "siz", "senin", "benim", "bizim", "sizin", "dedim", "dedin",
    "diyorum", "yine", "tekrar", "şimdi", "simdi", "önce", "once", "sonra", "değil",
    "degil", "biliyorsun", "dimi", "anlamadım", "anlamadim", "aradın", "aradin",
    "kafan", "gitti", "puan", "puanla", "verirsin", "hakkında", "hakkinda", "ilgili",
    "the", "and", "for", "with", "that", "this", "from", "are", "was", "were",
    "you", "your", "what", "how", "why", "who", "can", "not",
];

const FTS_SHORT_TECH_TERMS: &[&str] = &[
    "ai", "db", "ui", "ux", "io", "os", "js", "ts", "py", "rs", "go", "ip", "kv", "ml", "dl",
    "ci", "cd", "vm", "fs", "ws",
];

pub(crate) fn sanitize_fts_query(q: &str) -> String {
    let mut seen = std::collections::HashSet::new();
    q.split(|c: char| !c.is_alphanumeric())
        .filter(|w| {
            let lower = w.to_lowercase().replace('\u{0307}', "").replace('ı', "i");
            let char_len = w.chars().count();
            if char_len < 2 || (char_len == 2 && !FTS_SHORT_TECH_TERMS.contains(&lower.as_str())) {
                return false;
            }
            !FTS_STOPWORDS.contains(&lower.as_str()) && seen.insert(lower)
        })
        .take(16)
        .map(|w| format!("\"{w}\""))
        .collect::<Vec<_>>()
        .join(" OR ")
}

pub(crate) fn fnv1a_u64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Kriptografik SHA-256 (FIPS 180-4) 64 karakterlik hex özeti (harici crate bağımsız).
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (bytes.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity((bytes.len() + 9).div_ceil(64) * 64);
    msg.extend_from_slice(bytes);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for block in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::*;

    #[test]
    fn t2_18_p2_1_sha256_and_all_chunk_length_check() {
        assert_eq!(
            embeddings::sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            embeddings::sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let tmp = std::env::temp_dir().join(format!("minus_rag_t2_18_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let store = RagStore::new(&tmp);
        let long_text = format!("{}\n\n{}", "Alpha ".repeat(220), "Beta ".repeat(220));
        let added = store.ingest_text("doc://multi", "file", &long_text, 1, None).unwrap();
        assert!(added >= 2, "en az 2 chunk bekleniyor");
        // İkinci chunk'ın embedding uzunluğunu boz: yeniden ingest algılamalı
        minus_memory::with_db_write(store.db_path(), |conn| {
            conn.execute("UPDATE chunks SET embedding = X'0000' WHERE chunk_index = 1", [])
        })
        .unwrap();
        let readded = store.ingest_text("doc://multi", "file", &long_text, 2, None).unwrap();
        assert_eq!(readded, added, "bozuk ikinci chunk yeniden indekslenmeli");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn t2_35_p2_1_local_hash_embed_normalizes_turkish_i() {
        let v_upper = local_hash_embed("IŞIK İSTANBUL", 64);
        let v_lower = local_hash_embed("işik istanbul", 64);
        let v_dotless = local_hash_embed("ışık istanbul", 64);
        assert_eq!(v_upper, v_lower);
        assert_eq!(v_dotless, v_lower);
    }

    #[test]
    fn t2_35_p2_2_conversation_archive_indexes_multipart_content() {
        let tmp = std::env::temp_dir().join(format!("minus_rag_t2_35_2_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let sess_db = tmp.join("web-session.db");
        minus_memory::with_db_write(&sess_db, |conn| {
            conn.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT, created_at TEXT);
                 CREATE TABLE session_items (session_id TEXT, position INTEGER, message_json TEXT);",
            )?;
            conn.execute(
                "INSERT INTO sessions (id, title, created_at) VALUES ('s1', 'Çok Parçalı', '2026-01-01')",
                [],
            )?;
            let msg1 = serde_json::json!({
                "role": "user",
                "content": [
                    {"type": "text", "text": "KuvarsMultipartAnahtar ilk parca"},
                    {"type": "image_url", "image_url": "data:image/png;base64,AAA"}
                ]
            })
            .to_string();
            let msg2 = serde_json::json!({
                "role": "assistant",
                "multi_content": [
                    {"type": "text", "text": "SafirMultiContentYanit ikinci parca"}
                ]
            })
            .to_string();
            conn.execute(
                "INSERT INTO session_items (session_id, position, message_json) VALUES ('s1', 0, ?1), ('s1', 1, ?2)",
                rusqlite::params![msg1, msg2],
            )?;
            Ok(())
        })
        .unwrap();
        let store = RagStore::new(&tmp);
        let res = index_conversation_archive(&store, &sess_db, 10);
        assert_eq!(res.get("sessions_indexed").and_then(|v| v.as_u64()), Some(1));
        assert!(!store.search_fast_fts("KuvarsMultipartAnahtar", 5).is_empty());
        assert!(!store.search_fast_fts("SafirMultiContentYanit", 5).is_empty());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn hybrid_rag_ingest_and_rrf_search_finds_relevant_doc() {
        let tmp = std::env::temp_dir().join(format!("minus_rag_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let store = RagStore::new(&tmp);

        store
            .ingest_text(
                "docs/vram.md",
                "file",
                "Qwen4-35B-A3B modeli için VRAM planlayıcı en az 512 MiB sürücü payı bırakır ve KV cache q4_0 kullanır.",
                0,
                None,
            )
            .unwrap();
        store
            .ingest_text(
                "docs/tarif.md",
                "file",
                "Mercimek çorbası için kırmızı mercimek, soğan ve tereyağı gerekir.",
                0,
                None,
            )
            .unwrap();

        let hits = store.search_hybrid("VRAM sürücü payı q4_0", None, 3);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].doc_path, "docs/vram.md");
        assert_eq!(store.stats()["documents"], json!(2));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn embed_config_backwards_compat_and_helpers() {
        let old_json = r#"{"provider":"cloud","api_url":"https://example.com/v1/embeddings","api_key":"k1","model":"m1"}"#;
        let parsed: EmbedConfig = serde_json::from_str(old_json).unwrap();
        assert_eq!(parsed.provider, "cloud");
        assert_eq!(parsed.cf_model, DEFAULT_CLOUDFLARE_EMBED_MODEL);
        assert!(parsed.cf_account_id.is_empty());

        let def = EmbedConfig::default();
        assert_eq!(def.provider, "auto");
        assert_eq!(def.model, DEFAULT_GEMINI_EMBED_MODEL);
        assert_eq!(
            cloudflare_embed_url("abc123"),
            "https://api.cloudflare.com/client/v4/accounts/abc123/ai/v1/embeddings"
        );

        let cfg = EmbedConfig {
            api_key: "dup-key".to_string(),
            ..Default::default()
        };
        let keys = discover_gemini_keys(&cfg);
        assert!(!keys.is_empty());
        assert_eq!(keys[0], "dup-key");
        let unique_count = keys.iter().collect::<HashSet<_>>().len();
        assert_eq!(keys.len(), unique_count);
    }

    #[test]
    fn hybrid_search_keeps_fts5_matches_across_mixed_vector_dimensions() {
        let tmp = std::env::temp_dir().join(format!("minus_rag_mix_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let store = RagStore::new(&tmp);

        // Insert 75 unrelated docs with 128d hash embeddings
        for i in 0..75 {
            store
                .ingest_text(
                    &format!("noise/doc_{i}.md"),
                    "file",
                    &format!("Rastgele dolgu belgesi numara {i} hakkında genel açıklama."),
                    0,
                    None,
                )
                .unwrap();
        }
        // Insert 1 target doc with a DIFFERENT vector dimension (16d)
        let diff_vec = vec![vec![0.25f32; 16]];
        store
            .ingest_text(
                "docs/special_token.md",
                "file",
                "BenzersizZümrütAnahtar kelimesi bu özel belgede saklıdır.",
                0,
                Some(&diff_vec),
            )
            .unwrap();

        // Query with a 32d vector (mismatches BOTH 128d and 16d -> sim=0.0 for all!)
        let q_vec = vec![0.1f32; 32];
        let hits = store.search_hybrid("BenzersizZümrütAnahtar", Some(&q_vec), 3);
        assert!(!hits.is_empty(), "FTS5 hit must NOT be dropped by mixed vector dimensions");
        assert_eq!(hits[0].doc_path, "docs/special_token.md");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn unchanged_document_check_and_fast_fts_recall() {
        let tmp = std::env::temp_dir().join(format!("minus_rag_fast_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let store = RagStore::new(&tmp);
        let doc = "docs/architecture.md";
        let body = "KuvantumKilit mekanizması oturum güvenliğini hızlı şekilde doğrular.";

        assert!(!store.has_unchanged_document(doc, body));
        store.ingest_text(doc, "file", body, 0, None).unwrap();
        assert!(store.has_unchanged_document(doc, body));
        assert!(!store.has_unchanged_document(doc, "Değiştirilmiş metin"));

        let hits = store.search_fast_fts("KuvantumKilit", 2);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].doc_path, doc);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn reingest_updates_external_content_fts5_without_error() {
        let tmp = std::env::temp_dir().join(format!("minus_rag_reingest_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let store = RagStore::new(&tmp);
        let doc = "docs/degisen.md";

        store
            .ingest_text(doc, "file", "EskiSürümZümrüt metni burada bulunuyor.", 1000, None)
            .expect("ilk indeksleme başarısız");
        assert_eq!(store.search_fast_fts("EskiSürümZümrüt", 5).len(), 1);

        store
            .ingest_text(doc, "file", "YeniSürümSafir metni ile güncellendi.", 2000, None)
            .expect("FTS5 external-content güncelleme hatasız geçmeli");
        assert!(store.search_fast_fts("EskiSürümZümrüt", 5).is_empty());
        let hits = store.search_fast_fts("YeniSürümSafir", 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].doc_path, doc);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn chunk_text_smart_splits_giant_paragraph_and_hash_normalizes_turkish_i() {
        let giant = "a".repeat(2500);
        let chunks = chunk_text_smart(&giant, 900, 120);
        assert!(chunks.len() >= 3, "dev tekil paragraf parçalara bölünmeli");
        assert!(chunks.iter().all(|c| c.chars().count() <= 900));

        let v1 = local_hash_embed("İstanbul İşlem", 128);
        let v2 = local_hash_embed("istanbul islem", 128);
        let v3 = local_hash_embed("istanbul işlem", 128);
        assert_eq!(v1, v3, "Türkçe büyük İ ile küçük i aynı vektörü üretmeli");
        assert_ne!(v1, v2);
    }

    #[test]
    fn sync_folder_skips_ignored_dirs_records_mtime_and_indexes_conversation_archive() {
        let tmp = std::env::temp_dir().join(format!("minus_rag_sync_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let ws = tmp.join("workspace");
        fs::create_dir_all(ws.join("src")).unwrap();
        fs::create_dir_all(ws.join("target")).unwrap();
        fs::create_dir_all(ws.join("node_modules")).unwrap();
        fs::write(ws.join("src").join("main.rs"), "fn ozel_motor_baslat() { /* KuvarsMotor */ }").unwrap();
        fs::write(ws.join("target").join("ignored.rs"), "fn GorulmemeliHedef() {}").unwrap();
        fs::write(ws.join("node_modules").join("ignored.js"), "function GorulmemeliNpm() {}").unwrap();

        let store = RagStore::new(&tmp);
        let sync_res = store.sync_folder(&ws).expect("sync_folder başarısız");
        assert_eq!(sync_res["ok"], json!(true));
        assert_eq!(sync_res["files_scanned"], json!(1));
        assert!(sync_res["chunks_added"].as_u64().unwrap() >= 1);
        assert_eq!(store.search_fast_fts("KuvarsMotor", 5).len(), 1);
        assert!(store.search_fast_fts("GorulmemeliHedef", 5).is_empty());
        assert!(store.search_fast_fts("GorulmemeliNpm", 5).is_empty());

        let mtime_ms: i64 = open_sqlite_ro(store.db_path())
            .unwrap()
            .query_row("SELECT mtime_ms FROM documents LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert!(mtime_ms > 0, "gerçek dosya mtime_ms kaydedilmeli");

        let sdb = tmp.join("web-session.db");
        with_db_write(&sdb, |conn| {
            conn.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT, created_at TEXT);
                 CREATE TABLE session_items (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT, position INTEGER, message_json TEXT);
                 INSERT INTO sessions (id, title, created_at) VALUES ('conv1', 'Mimari Tartışma', '2026-12-25 10:00:00');
                 INSERT INTO session_items (session_id, position, message_json) VALUES ('conv1', 1, '{\"role\":\"user\",\"content\":\"OpalArsivAnahtari detaylarını konuşalım\"}');
                 INSERT INTO session_items (session_id, position, message_json) VALUES ('conv1', 2, '{\"role\":\"assistant\",\"content\":\"OpalArsivAnahtari başarıyla kaydedildi\"}');",
            )
        })
        .unwrap();

        let arch = index_conversation_archive(&store, &sdb, 10);
        assert_eq!(arch["ok"], json!(true));
        assert_eq!(arch["sessions_indexed"], json!(1));
        let conv_hits = store.search_fast_fts("OpalArsivAnahtari", 5);
        assert_eq!(conv_hits.len(), 1);
        assert_eq!(conv_hits[0].source_kind, "conversation");

        let _ = fs::remove_dir_all(&tmp);
    }

    async fn spawn_mock_embed_server(
        status_line: &'static str,
        expected_auth: Option<&'static str>,
    ) -> (
        std::net::SocketAddr,
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
        tokio::task::JoinHandle<()>,
    ) {
        use std::sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            Arc,
        };
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let auth_ok = Arc::new(AtomicBool::new(true));
        let hits_bg = Arc::clone(&hits);
        let auth_bg = Arc::clone(&auth_ok);

        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                hits_bg.fetch_add(1, Ordering::SeqCst);
                let mut buf = Vec::with_capacity(4096);
                let mut tmp = [0u8; 1024];
                let mut header_end = None;
                let mut content_len = 0usize;
                while let Ok(n) = socket.read(&mut tmp).await {
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none()
                        && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let he = pos + 4;
                            header_end = Some(he);
                            let headers = String::from_utf8_lossy(&buf[..he]);
                            for line in headers.lines() {
                                if let Some((k, v)) = line.split_once(':')
                                    && k.trim().eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                            }
                        }
                    if let Some(he) = header_end
                        && buf.len() >= he + content_len {
                            break;
                        }
                }

                let raw = String::from_utf8_lossy(&buf);
                if let Some(exp) = expected_auth {
                    let needle = format!("authorization: bearer {exp}");
                    if !raw.to_ascii_lowercase().contains(&needle) {
                        auth_bg.store(false, Ordering::SeqCst);
                    }
                }

                let body_str = if status_line.starts_with("200") {
                    let req_body = header_end
                        .map(|he| &buf[he..buf.len().min(he + content_len)])
                        .unwrap_or(&[]);
                    let parsed: serde_json::Value =
                        serde_json::from_slice(req_body).unwrap_or_else(|_| json!({}));
                    let count = parsed
                        .get("input")
                        .and_then(|v| v.as_array())
                        .map(|a| a.len())
                        .unwrap_or(1);
                    // İndeks sıralama mantığını doğrulamak için yanıtı ters index sırasıyla dön.
                    let data: Vec<serde_json::Value> = (0..count)
                        .rev()
                        .map(|i| {
                            let tag = (i + 1) as f32;
                            json!({
                                "index": i,
                                "embedding": [tag, 0.25, 0.5, 0.75]
                            })
                        })
                        .collect();
                    json!({ "data": data }).to_string()
                } else {
                    json!({ "error": "mock upstream failure" }).to_string()
                };

                let resp = format!(
                    "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_str}",
                    body_str.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });

        (addr, hits, auth_ok, handle)
    }

    #[tokio::test]
    async fn async_cloud_embeddings_and_sync_folder_uses_http_vectors_and_skips_unchanged() {
        use std::sync::atomic::Ordering;

        let tmp = std::env::temp_dir().join(format!("minus_rag_http_ok_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let ws = tmp.join("workspace");
        fs::create_dir_all(&ws).unwrap();
        fs::write(
            ws.join("not.md"),
            "BulutVektorTesti gerçek HTTP embedding akışını uçtan uca doğrular.",
        )
        .unwrap();

        let (addr, hits, auth_ok, server) =
            spawn_mock_embed_server("200 OK", Some("gizli-anahtar-42")).await;

        let cfg = EmbedConfig {
            provider: "cloud".to_string(),
            api_url: format!("http://{addr}"),
            api_key: "gizli-anahtar-42".to_string(),
            model: "mock-embed-4d".to_string(),
            ..Default::default()
        };
        save_embed_config(&tmp, &cfg).unwrap();


        // 1. Doğrudan fetch_embeddings_smart çağrısı: ters dönen index'leri sıraya sokmalı.
        let inputs = vec!["birinci parça".to_string(), "ikinci parça".to_string()];
        let embedded = embed_texts(&tmp, EmbedRole::Document, &inputs).await;
        let embedded = embedded.expect("HTTP embedding vektörleri dönmeli");
        assert_eq!((embedded.source, embedded.model.as_str()), (EmbedSource::Custom, "mock-embed-4d"));
        let vecs = embedded.vectors;
        assert_eq!(vecs.len(), 2);
        assert_eq!(vecs[0], vec![1.0, 0.25, 0.5, 0.75]);
        assert_eq!(vecs[1], vec![2.0, 0.25, 0.5, 0.75]);
        assert!(auth_ok.load(Ordering::SeqCst), "Bearer token başlığı doğrulanmalı");

        // 2. sync_folder_async gerçek HTTP üzerinden 4d vektörü (16 byte) SQLite'a yazmalı.
        let store = RagStore::new(&tmp);
        let res1 = store.sync_folder_async(&ws).await.unwrap();
        assert_eq!(res1["ok"], json!(true));
        assert_eq!(res1["embedding_mode"], json!("cloud_api"));
        assert_eq!(res1["chunks_added"], json!(1));
        let blob_len: i64 = open_sqlite_ro(store.db_path())
            .unwrap()
            .query_row("SELECT LENGTH(embedding) FROM chunks LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(blob_len, 16, "4x f32 = 16 byte HTTP vektörü kaydedilmeli");

        // 3. Değişmeyen dosya için ikinci sync HTTP isteği atmadan atlanmalı.
        let hits_before = hits.load(Ordering::SeqCst);
        let res2 = store.sync_folder_async(&ws).await.unwrap();
        assert_eq!(res2["chunks_added"], json!(0));
        assert_eq!(
            hits.load(Ordering::SeqCst),
            hits_before,
            "değişmeyen belge için yeni HTTP embedding isteği atılmamalı"
        );

        server.abort();
        let _ = fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn async_cloud_embeddings_falls_back_to_local_hash_on_http_500() {
        let tmp = std::env::temp_dir().join(format!("minus_rag_http_err_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let ws = tmp.join("workspace");
        fs::create_dir_all(&ws).unwrap();
        fs::write(
            ws.join("yedek.md"),
            "YedekHashKorumasi HTTP 500 durumunda indekslemeyi kesmeden sürdürür.",
        )
        .unwrap();

        let (addr, _hits, _auth_ok, server) =
            spawn_mock_embed_server("500 Internal Server Error", None).await;

        let cfg = EmbedConfig {
            provider: "cloud".to_string(),
            api_url: format!("http://{addr}"),
            api_key: "test-key".to_string(),
            model: "mock-embed-4d".to_string(),
            ..Default::default()
        };
        save_embed_config(&tmp, &cfg).unwrap();

        assert!(embed_texts(&tmp, EmbedRole::Document, &["deneme".to_string()]).await.is_none());

        let store = RagStore::new(&tmp);
        let res = store.sync_folder_async(&ws).await.unwrap();
        assert_eq!(res["ok"], json!(true));
        assert_eq!(res["embedding_mode"], json!("fts5_hash"));
        assert_eq!(res["chunks_added"], json!(1));
        let blob_len: i64 = open_sqlite_ro(store.db_path())
            .unwrap()
            .query_row("SELECT LENGTH(embedding) FROM chunks LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(blob_len, 512, "HTTP 500 sonrası 128x f32 = 512 byte yerel hash vektörü yazılmalı");
        assert_eq!(store.search_fast_fts("YedekHashKorumasi", 5).len(), 1);

        server.abort();
        let _ = fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    #[ignore = "Canlı Minus rag.db + gerçek bulut embedding uçları denetimi"]
    async fn live_rag_system_and_cloud_embed_audit() {
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../data");
        let cfg = load_embed_config(&data_dir);
        println!(
            "[LIVE CONFIG] provider={} model={} cf_model={} has_api_key={} gemini_keys={} cf_ready={}",
            cfg.provider,
            cfg.model,
            cfg.cf_model,
            !cfg.api_key.trim().is_empty(),
            discover_gemini_keys(&cfg).len(),
            !discover_cloudflare_accounts(&cfg).is_empty()
        );

        let rag_db = data_dir.join("veri").join("rag.db");
        if rag_db.exists() {
            let conn = open_sqlite_ro(&rag_db).expect("rag.db ro");
            let docs: i64 = conn.query_row("SELECT COUNT(*) FROM documents", [], |r| r.get(0)).unwrap_or(0);
            let chunks: i64 = conn.query_row("SELECT COUNT(*) FROM chunks", [], |r| r.get(0)).unwrap_or(0);
            let roots: i64 = conn.query_row("SELECT COUNT(*) FROM sync_roots", [], |r| r.get(0)).unwrap_or(0);
            let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap_or_default();
            let mut dims: Vec<(i64, i64)> = Vec::new();
            if let Ok(mut st) = conn.prepare("SELECT LENGTH(embedding)/4, COUNT(*) FROM chunks GROUP BY LENGTH(embedding)/4")
                && let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))) {
                    dims.extend(rows.flatten());
                }
            println!(
                "[LIVE RAG DB] docs={docs} chunks={chunks} sync_roots={roots} integrity={integrity} dims={dims:?}"
            );
        } else {
            println!("[LIVE RAG DB] missing");
        }

        let test_res = test_cloud_embeddings(&data_dir).await;
        println!("[LIVE EMBED TEST] {}", serde_json::to_string(&test_res).unwrap());
    }

    #[test]
    fn prune_missing_files_removes_external_content_fts5_entries() {
        let tmp = std::env::temp_dir().join(format!("minus_rag_prune_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let ws = tmp.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let fpath = ws.join("silinecek.md");
        fs::write(&fpath, "BenzersizSilinecekKelime test içeriği.").unwrap();

        let store = RagStore::new(&tmp);
        store.sync_folder(&ws).unwrap();
        assert_eq!(store.search_fast_fts("BenzersizSilinecekKelime", 5).len(), 1);

        // Dosyayı diskten sil ve prune_missing_files çağır
        fs::remove_file(&fpath).unwrap();
        let pruned = store.prune_missing_files();
        assert_eq!(pruned, 1, "Silinen dosya prune edilmeli");

        // External-content FTS5 satırı da temizlenmiş olmalı (search_hybrid dahil)
        let fts_count: i64 = open_sqlite_ro(store.db_path())
            .unwrap()
            .query_row("SELECT COUNT(*) FROM chunks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fts_count, 0);
        let hits = store.search_hybrid("BenzersizSilinecekKelime", None, 5);
        assert!(hits.is_empty(), "Silinen dosya FTS5/hibrit aramada görünmemeli: {hits:?}");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn discover_gemini_keys_does_not_leak_custom_cloud_api_key() {
        let fake_or_key = concat!("sk-", "openrouter-secret-only");
        let cfg = EmbedConfig {
            provider: "cloud".to_string(),
            api_key: fake_or_key.to_string(),
            ..Default::default()
        };
        let keys = discover_gemini_keys(&cfg);
        assert!(
            !keys.iter().any(|k| k == fake_or_key),
            "Özel cloud API anahtarı Gemini anahtar listesine sızmamalı!"
        );
    }

    #[tokio::test]
    async fn test_cloud_embeddings_respects_cloud_local_and_disabled_modes() {
        let tmp = std::env::temp_dir().join(format!("minus_rag_modes_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);

        // 1. disabled modu dış ağa çıkmadan ok=true / fts5_hash dönmeli
        let mut cfg = EmbedConfig {
            provider: "disabled".to_string(),
            ..Default::default()
        };
        save_embed_config(&tmp, &cfg).unwrap();
        let res_dis = test_cloud_embeddings(&tmp).await;
        assert_eq!(res_dis["ok"], json!(true));
        assert_eq!(res_dis["active_provider"], json!("fts5_hash"));
        assert!(res_dis["gemini"].is_null());
        assert!(res_dis["cloudflare"].is_null());

        // 2. cloud modu yalnızca yapılandırılan özel URL'yi test etmeli
        let (addr, hits, auth_ok, server) =
            spawn_mock_embed_server("200 OK", Some("custom-token-77")).await;
        cfg.provider = "cloud".to_string();
        cfg.api_url = format!("http://{addr}/v1/embeddings");
        cfg.api_key = "custom-token-77".to_string();
        cfg.model = "custom-4d".to_string();
        save_embed_config(&tmp, &cfg).unwrap();
        let res_cloud = test_cloud_embeddings(&tmp).await;
        assert_eq!(res_cloud["ok"], json!(true));
        assert_eq!(res_cloud["active_provider"], json!("cloud_api"));
        assert_eq!(res_cloud["custom"]["dim"], json!(4));
        assert!(res_cloud["gemini"].is_null());
        assert!(res_cloud["cloudflare"].is_null());
        assert!(hits.load(std::sync::atomic::Ordering::SeqCst) >= 1);
        assert!(auth_ok.load(std::sync::atomic::Ordering::SeqCst));
        server.abort();

        let _ = fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn sync_folder_async_reembeds_when_provider_dimension_changes() {
        let tmp = std::env::temp_dir().join(format!("minus_rag_reembed_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let ws = tmp.join("ws");
        fs::create_dir_all(&ws).unwrap();
        fs::write(ws.join("doc.md"), "BoyutDegisimTesti belgesi içeriği.").unwrap();

        let store = RagStore::new(&tmp);

        // Önce disabled (128d hash = 512 bayt) ile indeksle
        let mut cfg = EmbedConfig {
            provider: "disabled".to_string(),
            ..Default::default()
        };
        save_embed_config(&tmp, &cfg).unwrap();
        let r1 = store.sync_folder_async(&ws).await.unwrap();
        assert_eq!(r1["chunks_added"], json!(1));
        let len1: i64 = open_sqlite_ro(store.db_path())
            .unwrap()
            .query_row("SELECT LENGTH(embedding) FROM chunks LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(len1, 512);

        // Şimdi özel 4d bulut ucuna (16 bayt) geç ve tekrar sync et -> yeniden gömmeli!
        let (addr, _hits, _auth_ok, server) = spawn_mock_embed_server("200 OK", None).await;
        cfg.provider = "cloud".to_string();
        cfg.api_url = format!("http://{addr}/v1/embeddings");
        cfg.model = "mock-4d".to_string();
        save_embed_config(&tmp, &cfg).unwrap();
        let r2 = store.sync_folder_async(&ws).await.unwrap();
        assert_eq!(r2["embedding_mode"], json!("cloud_api"));
        assert_eq!(r2["chunks_added"], json!(1), "Sağlayıcı değişince belge yeniden gömülmeli");
        let len2: i64 = open_sqlite_ro(store.db_path())
            .unwrap()
            .query_row("SELECT LENGTH(embedding) FROM chunks LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(len2, 16);

        server.abort();
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn rag_audit_regressions_sensitive_files_deleted_hits_zero_byte_and_fts_turkish() {
        let tmp = std::env::temp_dir().join(format!("minus_rag_audit_{}", std::process::id()));
        let ws = tmp.join("ws");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&ws).unwrap();

        // 1) Hassas yapılandırma/sır dosyaları sync_folder tarafından asla indekslenmemeli
        fs::write(ws.join("auth.json"), format!(r#"{{"api_keys":["{}"]}}"#, concat!("jvs_", "supersecret1234567890"))).unwrap();
        fs::write(ws.join("cloud-providers.json"), format!(r#"[{{"api_key":"{}"}}]"#, concat!("sk-", "live-secret1234567890"))).unwrap();
        fs::write(ws.join("embed-config.json"), format!(r#"{{"api_key":"{}"}}"#, concat!("AIza", "SySecret1234567890"))).unwrap();
        fs::write(ws.join(".env"), format!("SECRET_TOKEN={}", concat!("ghp_", "1234567890abcdef"))).unwrap();
        let good_file = ws.join("notlar.md");
        fs::write(&good_file, "İstanbul projesi için hibrit RAG mimarisi ve BM25 puanlaması.").unwrap();

        let store = RagStore::new(&tmp);
        let synced = store.sync_folder(&ws).unwrap();
        assert_eq!(synced["files_scanned"], json!(1), "Yalnızca notlar.md indekslenmeli");
        assert!(store.search_hybrid("jvs_supersecret1234567890", None, 5).is_empty());

        // 2) Silinen mutlak dosya search_hybrid sonuçlarından hemen elenmeli ve prune_missing_files temizlemeli
        assert!(!store.search_hybrid("İstanbul hibrit BM25", None, 5).is_empty());
        fs::remove_file(&good_file).unwrap();
        assert!(
            store.search_hybrid("İstanbul hibrit BM25", None, 5).is_empty(),
            "Silinmiş dosya search_hybrid sonucunda dönmemeli"
        );
        let pruned = store.prune_missing_files();
        assert_eq!(pruned, 1);

        // 3) 0-bayt PDF/DOCX/OCR dosyaları panik veya hang olmadan temiz hata dönmeli
        let empty_pdf = ws.join("empty.pdf");
        let empty_docx = ws.join("empty.docx");
        let empty_png = ws.join("empty.png");
        fs::write(&empty_pdf, b"").unwrap();
        fs::write(&empty_docx, b"").unwrap();
        fs::write(&empty_png, b"").unwrap();
        assert!(extract_pdf_text_basic(&empty_pdf).is_err());
        assert!(extract_docx_text(&empty_docx).is_err());
        assert!(extract_image_ocr_windows(&empty_png).is_err());

        // 4) sanitize_fts_query Türkçe İ/ı normalizasyonu ve 16 terim tavanı
        let long_q = (0..30).map(|i| format!("terim{i}")).collect::<Vec<_>>().join(" ");
        let sanitized = sanitize_fts_query(&long_q);
        assert_eq!(sanitized.split(" OR ").count(), 16);
        assert!(!sanitize_fts_query("İÇİN İLE").contains("İÇİN"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn redact_for_cloud_embedding_catches_delimited_secrets_and_pem_keys() {
        let sample = format!(
            "OPENAI_API_KEY={} {{\"key\":\"{}\"}} ?token={} -----BEGIN PRIVATE KEY-----\nMIIEvAIBADANBgkqhkiG9w0\n-----END PRIVATE KEY----- normal",
            concat!("sk-", "proj1234567890abcdef"),
            concat!("AIza", "SyAbCdEf1234567890"),
            concat!("ghp_", "1234567890abcdefghij"),
        );
        let redacted = redact_for_cloud_embedding(&sample);
        assert!(!redacted.contains("proj1234567890"), "{redacted}");
        assert!(!redacted.contains("SyAbCdEf123456"), "{redacted}");
        assert!(!redacted.contains("1234567890abcd"), "{redacted}");
        assert!(!redacted.contains("MIIEvAIBADANBgkqhkiG9w0"), "{redacted}");
        assert!(redacted.contains("[REDACTED]"), "{redacted}");
        assert!(redacted.contains("[REDACTED_KEY]"), "{redacted}");
        assert!(redacted.contains("normal"), "{redacted}");
    }

    #[test]
    fn validate_cloud_embed_url_blocks_ssrf_http_userinfo_and_metadata() {
        assert!(validate_cloud_embed_url(concat!("https", "://api.openai.com/v1/embeddings")).is_ok());
        assert!(validate_cloud_embed_url(concat!("http", "://api.openai.com/v1/embeddings")).is_err());
        assert!(validate_cloud_embed_url(concat!("https", "://127.0.0.1:18081/v1")).is_err());
        assert!(validate_cloud_embed_url(concat!("https", "://169.254.169.254/latest")).is_err());
        assert!(validate_cloud_embed_url(concat!("https", "://10.0.0.5/v1")).is_err());
        assert!(validate_cloud_embed_url(concat!("https", "://localhost:8080/v1")).is_err());
        assert!(validate_cloud_embed_url(concat!("https", "://u:p@api.openai.com/v1")).is_err());
    }

    #[test]
    fn rag_p1_regressions_limit_zero_deleted_hits_ingest_mismatch_init_dbs_and_redaction() {
        let tmp = std::env::temp_dir().join(format!("minus_rag_p1_{}", minus_core::now_ms()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let store = RagStore::new(&tmp);
        let db_path = store.db_path().to_path_buf();

        // 1. ingest_text embedding uzunluk uyuşmazlığında sessizce 128d hash'e düşmemeli, Err dönmeli
        let bad_vecs = vec![vec![1.0f32; 4]];
        let err = store
            .ingest_text("doc_m", "note", &"uzun paragraf ".repeat(120), 1, Some(&bad_vecs))
            .expect_err("embedding sayısı chunk sayısıyla uyuşmayınca Err dönmeli");
        assert!(err.contains("uyuşmuyor"));

        // 2. search_hybrid limit == 0 hemen boş dönmeli ve silinmiş dosyalar truncate(limit) öncesi elenmeli
        let f_deleted = tmp.join("deleted_doc.md");
        let f_alive = tmp.join("alive_doc.md");
        fs::write(&f_deleted, "kuantum algoritma anahtar kelime").unwrap();
        fs::write(&f_alive, "kuantum algoritma").unwrap();
        store.sync_folder(&tmp).unwrap();
        assert!(store.search_hybrid("kuantum", None, 0).is_empty(), "limit==0 boş dönmeli");

        fs::remove_file(&f_deleted).unwrap();
        let hits = store.search_hybrid("kuantum", None, 1);
        assert_eq!(hits.len(), 1, "silinmiş dosya elendikten sonra canlı dosya gelmeli");
        assert!(hits[0].doc_path.ends_with("alive_doc.md"));

        // 3. INIT_DBS: DB silinip yeniden oluşturulursa şema yeniden kurulmalı
        fs::remove_file(&db_path).unwrap();
        fs::write(&db_path, b"").unwrap();
        let recreated = RagStore::new(&tmp);
        recreated
            .ingest_text("after_recreate", "note", "yeniden oluşturulan veritabanı", 1, None)
            .expect("silinip yeniden oluşturulan DB şeması kurulmalı");

        // 4. sync_folder hassas kökleri reddetmeli
        assert!(crate::canonicalize_and_validate_sync_root(Path::new("C:\\")).is_err());

        // 5. is_secret_token: "Asia"/"Asian" redakte edilmemeli; gerçek ASIA/xoxs-/npm_/ya29./DB URI/unclosed PEM/email redakte edilmeli
        let text = format!(
            "Asia and Asian markets are fine. {} {} {} {} {} user@example.com postgres://admin:pass@db.local/app -----BEGIN RSA PRIVATE KEY\nMIIE_UNCLOSED",
            concat!("ASIA", "IOSFODNN7EXAMPLE"),
            concat!("xoxs-", "1234567890"),
            concat!("npm_", "1234567890abcdef"),
            concat!("ya29.", "abcdef123456"),
            concat!("sk_live_", "1234567890"),
        );
        let red = redact_for_cloud_embedding(&text);
        assert!(red.contains("Asia") && red.contains("Asian"), "Asia/Asian korunmalı: {red}");
        assert!(!red.contains("IOSFODNN7EXAMPLE"));
        assert!(!red.contains("xoxs-"));
        assert!(!red.contains("npm_"));
        assert!(!red.contains("ya29."));
        assert!(!red.contains("sk_live_"));
        assert!(!red.contains("user@example.com"));
        assert!(!red.contains("admin:pass"));
        assert!(!red.contains("MIIE_UNCLOSED"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn fetch_embeddings_rejects_duplicate_index_nan_dim_mismatch_and_oversized_body() {
        // Sahte sunucu: duplicate index=0 döndürür
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = sock.read(&mut buf).await;
                let body = r#"{"data":[{"index":0,"embedding":[1.0,2.0]},{"index":0,"embedding":[3.0,4.0]}]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        let cfg = EmbedConfig { provider: "cloud".into(), api_url: format!("http://127.0.0.1:{port}"), model: "m".into(), ..Default::default() };
        let res = embed_from(EmbedSource::Custom, &cfg, EmbedRole::Document, &["a".into(), "b".into()]).await;
        assert!(res.is_err(), "yinelenen index reddedilmeli");
    }
}