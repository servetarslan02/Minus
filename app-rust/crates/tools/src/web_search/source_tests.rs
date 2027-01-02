use super::*;
use std::cell::RefCell;

fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
}
fn hit(source: Source) -> Vec<Value> {
    vec![json!({ "title": "t", "href": "https://a.test", "snippet": "s", "source": source.id() })]
}

#[test]
fn keys_and_the_users_choice_decide_the_order() {
    let ids = |pairs: &[(&str, &str)], backup| sources(env(pairs), backup).iter().map(|(s, _)| s.id()).collect::<Vec<_>>();
    assert_eq!(ids(&[], true), ["duckduckgo", "exa-free"]);
    assert_eq!(ids(&[("BRAVE_API_KEY", " k ")], true), ["brave", "duckduckgo", "exa-free"]);
    assert_eq!(ids(&[("MINUS_WEB_SEARCH", "duckduckgo")], true), ["duckduckgo"]);
    assert_eq!(ids(&[("MINUS_WEB_SEARCH", "duckduckgo, tavily"), ("TAVILY_API_KEY", "k")], true), ["duckduckgo", "tavily"]);
    assert_eq!(ids(&[("TAVILY_API_KEY", "a\"\nurl = x")], true), ["duckduckgo", "exa-free"], "anahtar curl ayarına satır ekleyemez");
    assert_eq!(ids(&[], false), ["duckduckgo"]);
    assert!(ids(&[("MINUS_WEB_SEARCH", "exa-free")], false).is_empty(), "kapatılan yedek ortam değişkeniyle açılmaz");
    assert_eq!(ids(&[("EXA_API_KEY", "k")], false), ["exa", "duckduckgo"], "kendi anahtarı yedek sayılmaz");
}

#[test]
fn only_a_failure_sends_the_query_to_the_backup() {
    let list = sources(env(&[]), true);
    let asked = RefCell::new(Vec::new());
    let found = search_with(&Cooldown::default(), &list, |s, _, _| { asked.borrow_mut().push(s); Ok(Vec::new()) }, "zxqv", 5).unwrap();
    assert!(found.results.is_empty() && found.source == "DuckDuckGo");
    assert_eq!(*asked.borrow(), [Source::DuckDuckGo], "gerçekten sonuçsuz arama ikinci şirkete gitmez");

    asked.borrow_mut().clear();
    let cooldown = Cooldown::default();
    let ask = |s: Source, _: &str, _: Duration| {
        asked.borrow_mut().push(s);
        if s == Source::DuckDuckGo { Err(Failure::Blocked) } else { Ok(hit(s)) }
    };
    for _ in 0..2 {
        let found = search_with(&cooldown, &list, ask, "rust", 5).unwrap();
        assert_eq!(found.results[0]["source"], "exa-free");
        assert_eq!(found.source, "Exa (yedek; DuckDuckGo aramayı geçici olarak engelledi)");
    }
    assert_eq!(*asked.borrow(), [Source::DuckDuckGo, Source::ExaFree, Source::ExaFree], "engelleyen kaynak dinlenir");
}

#[test]
fn when_everything_fails_the_reason_is_plain_and_nobody_is_hammered() {
    let (cooldown, list, asked) = (Cooldown::default(), sources(env(&[]), true), RefCell::new(0));
    let ask = |s: Source, _: &str, _: Duration| {
        *asked.borrow_mut() += 1;
        Err(if s == Source::DuckDuckGo { Failure::Blocked } else { Failure::Limit })
    };
    let error = search_with(&cooldown, &list, ask, "rust", 5).unwrap_err();
    assert!(error.contains("DuckDuckGo aramayı geçici olarak engelledi; Exa kullanım sınırı doldu") && error.contains("sonuç olmadığı anlamına gelmez"), "{error}");
    let error = search_with(&cooldown, &list, ask, "rust", 5).unwrap_err();
    assert!(error.contains("En erken 10 dakika"), "{error}");
    assert_eq!(*asked.borrow(), 2, "dinlenen kaynaklara yeniden gidilmez; engeli uzatırdı");
    assert!(search_with(&cooldown, &[], ask, "rust", 5).is_err());
}

#[test]
fn a_search_works_as_soon_as_the_internet_is_back() {
    let (cooldown, list, online) = (Cooldown::default(), sources(env(&[]), true), RefCell::new(false));
    let ask = |s: Source, _: &str, _: Duration| if *online.borrow() { Ok(hit(s)) } else { Err(Failure::Down("sunucusuna bağlanılamadı".into())) };
    for _ in 0..4 {
        assert!(search_with(&cooldown, &list, ask, "rust", 5).is_err());
    }
    *online.borrow_mut() = true;
    assert_eq!(search_with(&cooldown, &list, ask, "rust", 5).unwrap().source, "DuckDuckGo");
}

#[test]
fn the_rest_grows_while_the_block_lasts_and_ends_with_a_success() {
    let (c, s, start) = (Cooldown::default(), Source::DuckDuckGo, Instant::now());
    let at = |minutes: u64| start + Duration::from_secs(minutes * 60);
    let wait = |now| c.admit(s, now).unwrap_err().1.as_secs() / 60;
    assert!(c.admit(s, start).is_ok());
    c.failed(s, &Failure::Blocked, start, start);
    assert_eq!(wait(start), 10);
    // Aynı anda başlamış ikinci arama aynı engele takıldı: süre katlanmaz.
    c.failed(s, &Failure::Blocked, start, start);
    assert_eq!(wait(start), 10);
    // Süre dolunca tek arama yoklar, aynı anda gelen öteki yedeğe gider.
    assert!(c.admit(s, at(11)).is_ok() && c.admit(s, at(11)).is_err());
    c.failed(s, &Failure::Blocked, at(11), at(11));
    assert_eq!(wait(at(11)), 20);
    c.failed(s, &Failure::Blocked, at(40), at(40));
    c.failed(s, &Failure::Blocked, at(90), at(90));
    assert_eq!(wait(at(90)), 60, "üst sınır bir saat");
    c.succeeded(s);
    assert!(c.admit(s, at(90)).is_ok());
    c.failed(s, &Failure::Down("x".into()), at(91), at(91));
    assert_eq!(wait(at(91)), 1, "kopan bağlantı kısa dinlenir, sayaç sıfırlanmıştır");
}

#[test]
fn parallel_searches_all_get_an_answer() {
    let (cooldown, list) = (Cooldown::default(), sources(env(&[]), true));
    let asked = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                let ask = |s: Source, _: &str, _: Duration| {
                    std::thread::sleep(Duration::from_millis(20));
                    if s == Source::DuckDuckGo { asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed); Err(Failure::Blocked) } else { Ok(hit(s)) }
                };
                assert_eq!(search_with(&cooldown, &list, ask, "rust", 5).unwrap().results.len(), 1);
            });
        }
    });
    let rests = cooldown.list();
    assert!(rests.len() == 1 && rests[0].until <= Instant::now() + Duration::from_secs(600), "sekiz arama tek engel sayılır");
}

#[test]
fn a_slow_first_source_leaves_time_for_the_backup() {
    let list = sources(env(&[("TAVILY_API_KEY", "k")]), true);
    let limits = RefCell::new(Vec::new());
    let _ = search_with(&Cooldown::default(), &list, |_, _, limit| { limits.borrow_mut().push(limit); Err(Failure::Changed) }, "x", 5);
    let limits = limits.borrow();
    assert!(limits[0] == FIRST_LIMIT && limits[1] == FIRST_LIMIT && limits[2] <= TOTAL_LIMIT && limits[2] > FIRST_LIMIT);
}

/// Bağlantıyı kabul edip susan sunucu: süre sınırı gerçekten işler.
#[test]
fn a_silent_server_is_left_on_time() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://{}/", listener.local_addr().unwrap());
    let started = Instant::now();
    let Failure::Down(why) = curl(&[&url], "", Duration::from_secs(1)).unwrap_err() else { panic!() };
    assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
    assert!(why.contains("zamanında") || why.contains("çalıştırılamadı"), "{why}");
}

#[test]
fn block_empty_and_changed_pages_are_told_apart() {
    // Engel sayfasının bilinen yapısı: aynı sayfa 202 ile de 200 ile de gelir.
    let block = r#"<html><head><title>DuckDuckGo</title></head><body><form id="challenge-form" action="//duckduckgo.com/anomaly.js?sv=html"><div class="anomaly-modal__title">Unfortunately, bots use DuckDuckGo too.</div><div class="anomaly-modal__description">Please complete the following challenge</div></form></body></html>"#;
    let empty = "<html><body><input name=\"q\" value=\"zxqv\"><div class=\"no-results\">No results found for <b>zxqv</b></div></body></html>";
    let empty_old = "<html><body><div class='result'>\n  No  results.\n</div></body></html>";
    let changed = "<html><body><input name=\"q\" value=\"no results\"><div class=\"yeni-sonuc\"><a href=\"https://a.test\">A</a></div></body></html>";
    let good = r#"<a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fa.test%2F">anomaly-modal nedir</a>"#;
    for status in [200, 202, 403, 429] {
        assert_eq!(read_ddg_page(status, block, 5), Err(Failure::Blocked), "{status}");
    }
    assert_eq!(read_ddg_page(202, "", 5), Err(Failure::Blocked));
    assert_eq!(read_ddg_page(200, empty, 5), Ok(Vec::new()));
    assert_eq!(read_ddg_page(200, empty_old, 5), Ok(Vec::new()));
    assert_eq!(read_ddg_page(200, changed, 5), Err(Failure::Changed));
    assert_eq!(read_ddg_page(200, &format!("<head><title>no results at DuckDuckGo</title></head>{changed}"), 5), Err(Failure::Changed));
    assert_eq!(read_ddg_page(200, "", 5), Err(Failure::Changed));
    assert_eq!(read_ddg_page(200, good, 5).unwrap().len(), 1, "engel sözü geçen gerçek sonuç engel sayılmaz");
    assert!(matches!(read_ddg_page(503, "", 5), Err(Failure::Down(_))));
}

#[test]
fn every_api_answer_gets_the_same_shape() {
    let exa = |text: &str| format!("event: message\ndata: {}\n\n", json!({"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":text}]}}));
    let cases = [
        (Source::Tavily, r#"{"results":[{"title":"Başlık","url":"https://a.test/1","content":"özet"},{"title":"x","url":"javascript:1"}]}"#.to_string()),
        (Source::Brave, r#"{"type":"search","web":{"results":[{"title":"<strong>Başlık</strong>","url":"https://a.test/1","description":"özet"}]}}"#.to_string()),
        (Source::Exa, r#"{"results":[{"title":"Başlık","url":"https://a.test/1","highlights":["özet"]}]}"#.to_string()),
        (Source::ExaFree, exa("Title: Başlık\nURL: https://a.test/1\nPublished: 2026\nHighlights:\nözet")),
    ];
    for (source, body) in cases {
        let found = read_api_answer(source, 200, &body, 5).unwrap();
        assert_eq!(found, [json!({ "title": "Başlık", "href": "https://a.test/1", "snippet": "özet", "source": source.id() })], "{source:?}");
    }
    assert!(read_api_answer(Source::Brave, 200, r#"{"type":"search"}"#, 5).unwrap().is_empty());
    assert!(read_api_answer(Source::ExaFree, 200, &exa("No search results found. Please try a different query."), 5).unwrap().is_empty());
}

#[test]
fn a_failing_backup_is_never_an_empty_answer() {
    let refused = |text: &str| json!({"jsonrpc":"2.0","id":1,"result":{"isError":true,"content":[{"type":"text","text":text}]}}).to_string();
    let free = |status, body: &str| read_api_answer(Source::ExaFree, status, body, 5).unwrap_err();
    assert_eq!(free(200, &refused("You've hit Exa's free MCP rate limit. To continue using without limits, create your own Exa API key.")), Failure::Limit);
    assert_eq!(free(200, &refused("API key required")), Failure::Login);
    assert_eq!(free(200, r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32001,"message":"Unauthorized"}}"#), Failure::Login);
    assert_eq!(free(401, ""), Failure::Login);
    assert_eq!(free(429, ""), Failure::Limit);
    assert_eq!(free(404, "<html>"), Failure::Changed);
    assert_eq!(free(200, "<html>bakım</html>"), Failure::Changed);
    assert_eq!(free(200, r#"{"jsonrpc":"2.0","id":1,"result":{"content":[]}}"#), Failure::Changed);
    assert_eq!(free(200, r#"{"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"{\"yeni\":1}"}]}}"#), Failure::Changed);
    assert_eq!(read_api_answer(Source::Tavily, 200, r#"{"detail":"x"}"#, 5).unwrap_err(), Failure::Changed);
    assert!(matches!(free(502, ""), Failure::Down(_)));
}

#[test]
fn the_model_sees_short_lines_the_source_and_no_ads() {
    let html = r#"<a class="result__a" href="https://duckduckgo.com/y.js?ad_domain=x">Reklam</a><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fa.test%2F">Gerçek</a><a class="result__snippet" href="x">özet</a>"#;
    let found = |results| Found { results, source: "DuckDuckGo".into() };
    assert_eq!(render_results("q", &found(parse_ddg_html(html, 5))), "Kaynak: DuckDuckGo\n\n1. Gerçek\nhttps://a.test/\nözet");
    assert!(render_results("q", &found(Vec::new())).contains("bulunamadı"));
}
