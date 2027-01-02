//! Gömme isteğini gönderir ve yanıtı çözer.

use minus_core::Locked as _;
use super::*;

/// Tek istekte gönderilen en çok metin; ücretsiz planın dakikalık sınırı metin sayısıyla işler.
pub(super) const BATCH: usize = 32;

/// Bu süre içinde yanıt gelmezse soru ikinci kaynağa da sorulur, önce gelen kullanılır.
pub(super) const HEDGE_AFTER: Duration = Duration::from_millis(400);

/// Son sorulan soru (model adıyla) ve vektörü.
pub(super) type RecentQuery = (String, Vec<f32>);

pub(super) fn with_role(model: &str, role: EmbedRole, text: &str) -> String {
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
pub(super) async fn custom_client(url: &str) -> Result<Client, CloudError> {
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

pub(super) fn parse_vectors(reply: &Value, expected: usize) -> Option<Vec<Vec<f32>>> {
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

pub(super) async fn request_vectors(client: &Client, url: &str, key: Option<&str>, model: &str, texts: &[String], timeout: Duration) -> Result<Vec<Vec<f32>>, CloudError> {
    let mut body = json!({ "model": model, "input": texts });
    if model.starts_with("gemini-embedding") {
        body["dimensions"] = json!(768);
    }
    let reply = post_json(client, url, key, &body, timeout).await?;
    parse_vectors(&reply, texts.len()).ok_or_else(|| CloudError::new(0, "beklenmeyen vektör yanıtı"))
}

/// `…/v1` ya da `…/openai` ile biten adrese yalnızca `/embeddings` eklenir; `/v1/v1` oluşmaz.
pub(super) fn embeddings_url(base: &str) -> String {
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
        && let Some((_, vector)) = RECENT.locked().iter().find(|(k, _)| k == key)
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
        let mut recent = RECENT.locked();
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
