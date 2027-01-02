//! Aramayı kaynaklarda sırayla dener ve sonucu yazar.

use super::*;

/// Bir aramanın bütün kaynaklarla birlikte en uzun süresi.
pub(super) const TOTAL_LIMIT: Duration = Duration::from_secs(15);

/// Arkasında yedek olan kaynağa verilen süre.
pub(super) const FIRST_LIMIT: Duration = Duration::from_secs(6);

/// Kaynakları sırayla dener; ilk yanıt veren aramayı bitirir. `backup`: DuckDuckGo yanıt veremeyince anahtarsız Exa'ya sorulsun mu.
pub fn search(query: &str, max_results: usize, backup: bool) -> Result<Found, String> {
    let list = sources(|name| std::env::var(name).ok(), backup);
    search_with(&COOLDOWN, &list, |source, key, limit| ask(source, key, query.trim(), max_results, limit), query, max_results)
}

/// Ayar ekranı için kaynakların durumu.
pub fn status(backup: bool) -> Value {
    let now = Instant::now();
    let rests = COOLDOWN.list();
    let rows = sources(|name| std::env::var(name).ok(), backup).into_iter().map(|(source, _)| {
        let rest = rests.iter().find(|r| r.source == source && r.until > now);
        json!({
            "id": source.id(),
            "name": source.name(),
            "ready": rest.is_none(),
            "reason": rest.map(|r| r.why.to_string()),
            "retry_secs": rest.map(|r| (r.until - now).as_secs()),
        })
    });
    Value::Array(rows.collect())
}

pub(super) fn search_with(cooldown: &Cooldown, list: &[(Source, String)], ask: impl Fn(Source, &str, Duration) -> Result<Vec<Value>, Failure>, query: &str, max_results: usize) -> Result<Found, String> {
    if query.trim().is_empty() {
        return Err("Sorgu boş".to_string());
    }
    if max_results == 0 {
        return Ok(Found { results: Vec::new(), source: "aranmadı".into() });
    }
    if list.is_empty() {
        return Err("Web araması için açık kaynak yok; MINUS_WEB_SEARCH ayarını ya da yedek kaynağı kontrol edin.".to_string());
    }
    let started = Instant::now();
    let mut failures: Vec<String> = Vec::new();
    let mut soonest: Option<Duration> = None;
    // Hepsi dinleniyorsa bağlantısı kopmuş olanlar yine denenir: internet geri geldiğinde kullanıcı beklemez. Engelleyen
    // kaynak ise beklemeden denenmez, engeli uzatırdı.
    let nobody_ready = list.iter().all(|(s, _)| cooldown.resting(*s, started).is_some());
    for (i, (source, key)) in list.iter().enumerate() {
        let left = TOTAL_LIMIT.saturating_sub(started.elapsed());
        if left < Duration::from_secs(1) {
            break;
        }
        let asked = Instant::now();
        let retry = nobody_ready && matches!(cooldown.resting(*source, asked), Some(Failure::Down(_)));
        if !retry && let Err((why, wait)) = cooldown.admit(*source, asked) {
            failures.push(format!("{} {why}", source.name()));
            soonest = Some(soonest.map_or(wait, |s| s.min(wait)));
            continue;
        }
        let limit = if i + 1 < list.len() { left.min(FIRST_LIMIT) } else { left };
        match ask(*source, key, limit) {
            Ok(results) => {
                cooldown.succeeded(*source);
                let source = match failures.as_slice() {
                    [] => source.name().to_string(),
                    _ => format!("{} (yedek; {})", source.name(), failures.join("; ")),
                };
                return Ok(Found { results: results.into_iter().take(max_results).collect(), source });
            }
            Err(why) => {
                cooldown.failed(*source, &why, asked, Instant::now());
                failures.push(format!("{} {why}", source.name()));
            }
        }
    }
    let wait = soonest.map_or(String::new(), |s| format!(" En erken {} dakika sonra yeniden denenir.", s.as_secs().div_ceil(60).max(1)));
    Err(format!("Web araması şu anda çalışmıyor: {}. Bu, internette sonuç olmadığı anlamına gelmez.{wait}", failures.join("; ")))
}

/// Modele giden ve arama kutusunda görünen sonuç: kaynak satırı, sonra başlık, adres ve özet.
pub fn render_results(query: &str, found: &Found) -> String {
    let results = &found.results;
    if results.is_empty() {
        return format!("Kaynak: {}\n'{query}' için sonuç bulunamadı.", found.source);
    }
    let text = |r: &Value, key: &str| r[key].as_str().unwrap_or("").to_string();
    let rows = results.iter().enumerate().map(|(i, r)| {
        let snippet = text(r, "snippet");
        let snippet = if snippet.is_empty() { String::new() } else { format!("\n{snippet}") };
        format!("{}. {}\n{}{snippet}", i + 1, text(r, "title"), text(r, "href"))
    });
    format!("Kaynak: {}\n\n{}", found.source, rows.collect::<Vec<_>>().join("\n\n"))
}
