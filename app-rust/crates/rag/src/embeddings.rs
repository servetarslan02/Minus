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
        || low.starts_with("mns_")
        || low.starts_with("jvs_")
        || low.starts_with("gsk_")
        || low.starts_with("xai-")
        || low.starts_with("pplx-")
        || (core.starts_with("eyJ") && core.len() >= 24 && core.split('.').count() == 3)
}

/// Özel anahtar (PEM) bloklarını siler. Belge parçalara bölünmeden önce de uygulanır; yoksa anahtarın ortası başka parçada kalır.
pub(crate) fn mask_private_keys(text: &str) -> String {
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
    let no_pem = mask_private_keys(text);
    let no_db = redact_db_uris(&no_pem);
    let mut out = String::with_capacity(no_db.len());
    let mut tok_start: Option<usize> = None;
    let is_delim = |c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '=' | ':' | '?' | '&' | '"' | '\'' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '`' | '|' | '*' | '\\'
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
            Self::Local => {
                let file = crate::find_local_embedding_gguf();
                return file.and_then(|f| Some(f.file_stem()?.to_str()?.to_ascii_lowercase())).unwrap_or_else(|| "local".into());
            }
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

/// `…/v1` ya da `…/openai` ile biten adrese yalnızca `/embeddings` eklenir; `/v1/v1` oluşmaz.
fn embeddings_url(base: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    let last = base.rsplit('/').next().unwrap_or("");
    let versioned = last == "openai" || last.strip_prefix('v').is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()));
    match last {
        "embeddings" => base.to_string(),
        _ if versioned => format!("{base}/embeddings"),
        _ => format!("{base}/v1/embeddings"),
    }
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
                let url = embeddings_url(&base);
                let (client, key) = if source == EmbedSource::Local {
                    (Client::builder().no_proxy().build().unwrap_or_default(), None)
                } else {
                    (custom_client(&url).await?, Some(cfg.usable_key()).filter(|k| !k.is_empty()))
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
    block_on(|| embed_query_fast(data_dir, text, &ready))?
}

/// Eşzamansız işi ayrı bir iş parçacığında bitirir. Tek iş parçacıklı ortamın kendisi çağıranı beklediğinden orada yeni ortam kurulur.
pub(crate) fn block_on<T: Send, F: Future<Output = T>>(work: impl FnOnce() -> F + Send) -> Option<T> {
    let shared = tokio::runtime::Handle::try_current().ok().filter(|h| h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread);
    let run = || match shared {
        Some(runtime) => Some(runtime.block_on(work())),
        None => Some(tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?.block_on(work())),
    };
    std::thread::scope(|scope| scope.spawn(run).join().ok()?)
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
        "active_provider": active.unwrap_or(crate::store::WORDS_ONLY),
        "gemini": gemini,
        "cloudflare": cloudflare,
        "custom": custom,
        "local": local
    })
}

#[cfg(test)]
mod tests {
    use crate::*;
    use serde_json::json;
    use std::{collections::HashSet, fs};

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
    async fn vectors_arrive_in_input_order_whatever_the_reply_order() {
        use std::sync::atomic::Ordering;

        let tmp = std::env::temp_dir().join(format!("minus_rag_http_ok_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);

        let (addr, _hits, auth_ok, server) =
            spawn_mock_embed_server("200 OK", Some("gizli-anahtar-42")).await;

        let cfg = EmbedConfig {
            provider: "cloud".to_string(),
            api_url: format!("http://{addr}"),
            api_key: "gizli-anahtar-42".to_string(),
            model: "mock-embed-4d".to_string(),
            ..Default::default()
        };
        save_embed_config(&tmp, &cfg).unwrap();

        let inputs = vec!["birinci parça".to_string(), "ikinci parça".to_string()];
        let embedded = embed_texts(&tmp, EmbedRole::Document, &inputs).await;
        let embedded = embedded.expect("HTTP embedding vektörleri dönmeli");
        assert_eq!((embedded.source, embedded.model.as_str()), (EmbedSource::Custom, "mock-embed-4d"));
        let vecs = embedded.vectors;
        assert_eq!(vecs.len(), 2);
        assert_eq!(vecs[0], vec![1.0, 0.25, 0.5, 0.75]);
        assert_eq!(vecs[1], vec![2.0, 0.25, 0.5, 0.75]);
        assert!(auth_ok.load(Ordering::SeqCst), "Bearer token başlığı doğrulanmalı");
        server.abort();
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

        // 1. disabled modu dış ağa çıkmadan ok=true / yalnızca sözcük dönmeli
        let mut cfg = EmbedConfig {
            provider: "disabled".to_string(),
            ..Default::default()
        };
        save_embed_config(&tmp, &cfg).unwrap();
        let res_dis = test_cloud_embeddings(&tmp).await;
        assert_eq!(res_dis["ok"], json!(true));
        assert_eq!(res_dis["active_provider"], json!(crate::WORDS_ONLY));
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

    #[test]
    fn redaction_keeps_ordinary_words_and_masks_known_token_shapes() {
        // "Asia"/"Asian" redakte edilmemeli; gerçek ASIA/xoxs-/npm_/ya29./DB URI/unclosed PEM/email redakte edilmeli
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
    }

    #[test]
    fn a_key_goes_only_to_the_address_it_was_given_for() {
        let mut cfg = EmbedConfig { provider: "cloud".into(), api_url: "https://api.openai.com/v1".into(), ..Default::default() };
        cfg.set_key("gizli");
        cfg.bind_key();
        assert_eq!((cfg.usable_key(), cfg.api_key_for.as_str()), ("gizli", "api.openai.com"));
        cfg.provider = "gemini".into();
        assert!(cfg.usable_key().is_empty() && !discover_gemini_keys(&cfg).contains(&"gizli".to_string()), "OpenAI anahtarı Google'a gitmez");
        cfg.provider = "cloud".into();
        cfg.api_url = "https://baska-saglayici.example/v1".into();
        assert!(cfg.usable_key().is_empty());
        cfg.api_url = "https://api.openai.com/v1/embeddings".into();
        assert_eq!(cfg.usable_key(), "gizli", "aynı yerin başka yolu sayılmaz");
        // Eski ayar dosyasında alan yoktur; ilk değişiklikte o anki sağlayıcıya bağlanır.
        let mut old: EmbedConfig = serde_json::from_str(r#"{"provider":"auto","api_key":"AIza-eski"}"#).unwrap();
        old.bind_key();
        old.provider = "cloud".into();
        old.api_url = "https://api.openai.com/v1".into();
        assert!(old.usable_key().is_empty());
    }

    #[test]
    fn base_address_is_completed_without_doubling_the_version() {
        for (base, url) in [
            ("https://api.openai.com/v1", "https://api.openai.com/v1/embeddings"),
            ("https://api.openai.com/v1/", "https://api.openai.com/v1/embeddings"),
            ("https://api.openai.com", "https://api.openai.com/v1/embeddings"),
            ("https://openrouter.ai/api/v1/embeddings", "https://openrouter.ai/api/v1/embeddings"),
            ("https://generativelanguage.googleapis.com/v1beta/openai", "https://generativelanguage.googleapis.com/v1beta/openai/embeddings"),
            ("http://127.0.0.1:18084", "http://127.0.0.1:18084/v1/embeddings"),
        ] {
            assert_eq!(super::embeddings_url(base), url);
        }
    }

    #[test]
    fn secrets_inside_markdown_and_tables_are_masked() {
        let key = concat!("sk-", "proj1234567890abcdef");
        for text in [format!("anahtar `{key}` burada"), format!("| ad | {key} |"), format!("**{key}**")] {
            let masked = redact_for_cloud_embedding(&text);
            assert!(!masked.contains(key) && masked.contains("[REDACTED]"), "{masked}");
        }
    }
}
