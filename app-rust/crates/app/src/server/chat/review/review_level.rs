//! Biten işin ne kadar denetleneceğine sunucu karar verir; modele sorulmaz. Karar isteğin sözüne değil, önce turda
//! gerçekten olanlara bakar: sohbet, soru, arama, okuma, yazı ve küçük kod değişikliği hiç denetlenmez.

use super::code_read::is_code;
use std::path::Path;

/// Denemelerin yapılacağı klasörün adı; denetim açtıysa denetim bitince silinir.
pub(super) const TRIAL_DIR: &str = ".minus-deneme";

/// Bu kadar satıra kadar tek dosyalık değişiklik küçük iştir.
const SMALL_LINES: usize = 10;
/// Tek dosyada bundan çok kod yazıldıysa iş gerçek bir iştir.
const LARGE_LINES: usize = 40;
/// Hız istense de bu kadar çok ve hiç çalışmamış kod "hazır" diye bırakılmaz; denenmediği söylenir.
const TELL_LINES: usize = 100;
/// Son değişiklikten sonra bu kadar ayrı başarılı deneme yapılmışsa iş zaten denenmiştir.
const PROVEN_TRIALS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Level {
    /// Ek model çağrısı yok, kullanıcı hiçbir şey görmez.
    None,
    /// Yalnızca denenmediği söyletilir; kullanıcı hız istemiştir.
    Tell,
    /// Yalnızca eksik kanıt istenir.
    Light,
    /// Model işini yıkmaya çalışarak dener.
    Thorough,
}

impl Level {
    /// En çok araç turu.
    pub(super) fn max_rounds(self) -> usize {
        match self {
            Self::None => 0,
            Self::Tell => 1,
            Self::Light => 3,
            Self::Thorough => 12,
        }
    }

    pub(super) fn max_time(self) -> std::time::Duration {
        std::time::Duration::from_secs(match self {
            Self::None => 0,
            Self::Tell => 60,
            Self::Light => 120,
            Self::Thorough => 480,
        })
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Tell => "tell",
            Self::Light => "light",
            Self::Thorough => "thorough",
        }
    }
}

/// Turda olanların özeti.
#[derive(Clone, Debug, Default)]
pub(super) struct Facts {
    /// Anlamlı biçimde değişen kod dosyaları (denemeler, sınama dosyaları, yalnız açıklama ya da sayı değişiklikleri hariç).
    pub(super) code_files: usize,
    pub(super) code_lines: usize,
    /// Son kod değişikliğinden sonra o kodu çalıştırıp görünür biçimde başarıyla biten farklı denemeler.
    pub(super) trials: usize,
    /// Kod son hâliyle hiç çalıştırılmadı ve yanıt bunu söylemiyor.
    pub(super) silent: bool,
    /// Ne olursa olsun söylenmesi gerekenler: başarısız son deneme, asılsız "test ettim", bozuk dosya.
    pub(super) faults: Vec<String>,
    /// Geri alınamayan işler: bakılmadan bırakılan toplu silme. Deneyerek değil, okuyarak denetlenir.
    pub(super) risks: Vec<String>,
    /// İş küçük değilse istenen eksikler: hiç çalıştırılmamış kod gibi.
    pub(super) missing: Vec<String>,
}

pub(super) fn choose(request: &str, facts: &Facts) -> (Level, Vec<String>) {
    let asked = Asked::read(request);
    let quick = (asked.quick || asked.no_tests) && !asked.thorough;
    let (files, lines) = (facts.code_files, facts.code_lines);
    let small = files <= 1 && lines <= SMALL_LINES;
    // İki dosyada birer satır küçük bir iştir; üç dosya ya da iki dosyada çok satır değildir.
    let real = files > 0 && (asked.thorough || lines > LARGE_LINES || files > 2 || (lines > SMALL_LINES && (files > 1 || asked.fix)));
    let proven = facts.trials >= PROVEN_TRIALS;
    let mut gaps = facts.faults.clone();
    gaps.extend(facts.risks.iter().filter(|_| !proven).cloned());
    if real && !quick && !(gaps.is_empty() && proven) {
        gaps.extend(facts.missing.iter().cloned());
        return (Level::Thorough, gaps);
    }
    if !small && !quick {
        gaps.extend(facts.missing.iter().cloned());
    }
    if gaps.is_empty() && quick && !asked.no_tests && facts.silent && lines > TELL_LINES {
        return (Level::Tell, Vec::new());
    }
    (if gaps.is_empty() { Level::None } else { Level::Light }, gaps)
}

/// Kullanıcının sözünden anlaşılanlar. Yalnızca seviyeyi ayarlar; kod değişmediyse hiçbiri denetim başlatmaz.
#[derive(Debug, Default, PartialEq, Eq)]
struct Asked {
    fix: bool,
    thorough: bool,
    quick: bool,
    /// Denenmesini açıkça istemedi.
    no_tests: bool,
}

fn words(text: &str) -> Vec<String> {
    minus_memory::normalize_tr_lower(text).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

fn has_phrase(words: &[String], phrases: &[&str]) -> bool {
    phrases.iter().any(|p| {
        let p: Vec<&str> = p.split(' ').collect();
        words.windows(p.len()).any(|w| w.iter().zip(&p).all(|(a, b)| a == b))
    })
}

fn has_stem(words: &[String], stems: &[&str]) -> bool {
    words.iter().any(|w| stems.iter().any(|s| w.starts_with(s)))
}

impl Asked {
    fn read(request: &str) -> Self {
        let w = words(request);
        Self {
            fix: has_stem(&w, &["düzelt", "duzelt", "onar", "gider", "debug", "repair", "çalişmiyor", "calismiyor", "çöküyor", "cokuyor", "crash"]) || has_phrase(&w, &["fix", "bug"]) || (has_stem(&w, &["hata", "sorun", "bug"]) && has_stem(&w, &["çöz"])),
            thorough: has_stem(&w, &["sağlam", "saglam", "yikici", "kusursuz", "thorough"])
                || has_phrase(&w, &["iyice test", "iyice dene", "her ihtimali", "her olasiliği", "tüm olasiliklari", "her durumu", "kapsamli test", "detayli test", "siki test", "siki denetle", "production ready"]),
            quick: has_stem(&w, &["hizlica", "quickly"]) || has_phrase(&w, &["çabucak", "acele"]),
            no_tests: has_phrase(&w, &["test etme", "test etmeden", "testsiz", "deneme yapma", "denemeden", "denemene gerek", "test etmene gerek", "sadece yaz", "çaliştirma", "no tests", "just write"]),
        }
    }
}

/// Kök, yalnızca ad ekleriyle mi uzamış: "uygulaması" evet, "uygulamalı" hayır.
fn inflects(word: &str, stem: &str) -> bool {
    const ENDINGS: [&str; 44] = [
        "", "i", "u", "ü", "a", "e", "yi", "yu", "yü", "ya", "ye", "ni", "nu", "nü", "si", "su", "sü", "sini", "sunu", "sünü", "ini", "unu", "ünü", "m", "im", "um", "üm", "imi", "umu", "ümü", "mi", "mizi", "lar", "ler", "lari", "leri", "larini", "lerini", "s",
        "daki", "deki", "ndaki", "sindaki", "nun",
    ];
    word.strip_prefix(stem).is_some_and(|rest| ENDINGS.contains(&rest))
}

/// İstek kod yazdırıyor ya da düzelttiriyor mu? Başta verilen kısa notun ölçüsüdür, denetim başlatmaz. Emin olunmayan
/// istekte not verilmez: iş gerçekten koda dönerse not ilk yazmadan sonra zaten gelir.
pub(super) fn asks_for_code(request: &str) -> bool {
    const CODE: [&str; 32] = [
        "kod", "kodu", "uygulama", "oyun", "api", "sunucu", "sunucusu", "script", "betik", "betiğ", "modül", "fonksiyon", "site", "sitesi", "websitesi", "arayüz", "eklenti", "bot", "botu", "sinif", "sinifi", "bileşen", "app", "server",
        "function", "website", "game", "class", "component", "module", "plugin", "scripti",
    ];
    let asked = Asked::read(request);
    if asked.quick || asked.no_tests || request.trim_end().ends_with('?') {
        return false;
    }
    let all = words(request);
    if has_stem(&all, &["öner", "anlat", "açikla", "öğret", "nedir", "fikir", "explain", "suggest"]) {
        return false;
    }
    // Yapılan şey eylemin hemen önünde durur ("site yap"); onarılan şeyin araya parçası girebilir ("sitedeki hatayı düzelt").
    // "X için", "X hakkında" işin konusudur, istenen şey ondan sonra gelir.
    let after = all.iter().rposition(|w| matches!(w.as_str(), "için" | "hakkinda" | "ilgili" | "konusunda" | "dair")).map_or(0, |i| i + 1);
    let w = &all[after..];
    let is_code_word = |w: &String| CODE.iter().any(|c| inflects(w, c));
    let repairs = |w: &String| ["düzelt", "duzelt", "onar", "refactor", "böl", "taşi"].iter().any(|s| w.starts_with(s));
    let verb = |w: &String| repairs(w) || matches!(w.as_str(), "yap" | "yaz" | "kur" | "istiyorum" | "lazim" | "gerek" | "gerekiyor" | "ekle" | "hazirla" | "çikar") || ["oluştur", "geliştir", "kodla", "tasarla"].iter().any(|s| w.starts_with(s));
    let turkish = w.iter().enumerate().any(|(i, x)| verb(x) && w[i.saturating_sub(if repairs(x) { 3 } else { 1 })..i].iter().any(is_code_word));
    let english = w.iter().enumerate().any(|(i, x)| {
        matches!(x.as_str(), "write" | "make" | "build" | "create" | "implement" | "fix" | "add" | "refactor" | "develop") && w[i + 1..].iter().take(5).take_while(|n| !matches!(n.as_str(), "about" | "for" | "on")).any(is_code_word)
    });
    turkish || english
}

/// Yanıtın cümleleri, kod blokları dışında.
fn sentences(answer: &str) -> Vec<Vec<String>> {
    let prose: String = answer.split("```").step_by(2).collect::<Vec<_>>().join("\n");
    // Soru cümlesi iddia değildir.
    prose.split_inclusive(['.', '!', '\n', ';', ':', '?']).filter(|t| !t.ends_with('?')).map(words).filter(|s| !s.is_empty()).collect()
}

/// Yanıt, kodun çalıştığını kesin bir sözle söylüyor mu? "Artık çalışır" gibi beklentiler sayılmaz.
pub(super) fn claims_it_works(answer: &str) -> bool {
    !admits_no_trial(answer)
        && sentences(answer).iter().any(|s| {
            has_phrase(s, &["sorunsuz çalişiyor", "hatasiz çalişiyor", "kusursuz çalişiyor", "sorunsuz bir şekilde çalişiyor", "hatasiz bir şekilde çalişiyor", "works perfectly", "works without issues"])
                || (has_phrase(s, &["emin oldum", "emin olduk", "teyit ettim"]) && has_stem(s, &["çalişti", "geçtiğin"]))
        })
}

/// Birinci kişi geçmiş zaman ya da edilgen: "ettim", "çalıştırdık", "denendi".
const DONE: [&str; 30] = [
    "denedim", "denedik", "denendi", "sinadim", "sinadik", "sinandi", "çaliştirdim", "çaliştirdik", "çaliştirildi", "doğruladim", "doğruladik", "doğrulandi", "test ettim", "test ettik", "test edildi", "testten geçirdim", "testten geçti", "testten geçirildi", "testlerden geçti",
    "testlerden geçirdim", "testleri geçti", "testler geçti", "testler geçiyor", "testleri geçiyor", "test geçti", "testleri çaliştirdim", "testler başarili", "testleri başarili", "testler sorunsuz", "testler tamam",
];

/// Modelin yanıtı bir şeyin denendiğini söylüyor mu? "Çalıştırdım diyemem" gibi geri alınan söz sayılmaz.
pub(super) fn claims_trial(answer: &str) -> bool {
    // "Daha önce test edildi, ben denemedim": söyleyen kendisi denemediğini belirtiyorsa edilgen söz iddia değildir.
    let admits = admits_no_trial(answer);
    sentences(answer).iter().any(|s| {
        // Ardından gelen iki sözcük sözü geri alıyorsa ya da soruysa iddia değildir.
        let stands = |end: usize| !s[end..].iter().take(2).any(|w| matches!(w.as_str(), "mi" | "mu" | "mü" | "değil" | "sanma" | "sayilmaz") || ["diyem", "söyleyem", "demiyor", "demek"].iter().any(|k| w.starts_with(k)));
        let claim = |phrase: &str| {
            let p: Vec<&str> = phrase.split(' ').collect();
            s.windows(p.len()).enumerate().any(|(i, w)| w.iter().zip(&p).all(|(a, b)| a == b) && stands(i + p.len()))
        };
        let first_person = |from: usize| s[from..].iter().any(|w| ["dim", "dum", "düm", "tim", "tum", "tüm", "dik", "duk", "dük", "tik", "tuk", "tük"].iter().any(|e| w.len() > 4 && w.ends_with(e)));
        let checked = claim("kontrol ettim") || claim("kontrol ettik") || claim("kontrol edildi");
        let works = has_phrase(s, &["çalişiyor", "sorunsuz", "hatasiz", "works", "geçiyor"]);
        // "çalıştırıp gördüm" iddiadır, "çalıştırıp görebilirsin" değildir: söyleyen kişi ardından gelir.
        let gerund = s.iter().enumerate().any(|(i, w)| (matches!(w.as_str(), "çaliştirip" | "deneyip" | "deneyerek" | "çaliştirarak" | "sinayip") || (i > 0 && s[i - 1].starts_with("test") && matches!(w.as_str(), "edip" | "ederek"))) && first_person(i + 1));
        let made = s.windows(2).any(|w| (w[0].starts_with("deneme") || w[0].starts_with("test")) && matches!(w[1].as_str(), "yaptim" | "yaptik" | "yapildi"));
        let tests_pass = has_stem(s, &["test"]) && ["geçti", "geçiyor", "başarili", "başariyla"].iter().any(|p| claim(p));
        let when_i_tried = has_stem(s, &["denediğim", "çaliştirdiğim", "sinadiğim"]) || s.windows(2).any(|w| w[0].starts_with("test") && w[1].starts_with("ettiğim"));
        let opened = has_stem(s, &["tarayicida", "ekranda"]) && first_person(0);
        let english = [&["tested"][..], &["i", "ran"], &["i", "ve", "run"], &["i", "have", "run"], &["ran", "it"], &["ran", "the"], &["verified"], &["tests", "pass"], &["tests", "passed"], &["tests", "are", "passing"]].iter().any(|p| {
            s.windows(p.len()).enumerate().any(|(i, w)| w.iter().zip(p.iter()).all(|(a, b)| a == b) && !s[i.saturating_sub(3)..i].iter().any(|n| matches!(n.as_str(), "not" | "never" | "haven" | "hasn" | "wasn" | "t" | "be" | "cannot" | "if")))
        });
        let own = |p: &str| p.ends_with("dim") || p.ends_with("dik") || p.ends_with("tim") || p.ends_with("tik");
        let tests_pass = tests_pass && !admits;
        DONE.iter().any(|p| (own(p) || !admits) && claim(p)) || (checked && works) || gerund || made || tests_pass || when_i_tried || opened || english
    })
}

/// Yanıt, denenmediğini kendisi söylüyor mu?
pub(super) fn admits_no_trial(answer: &str) -> bool {
    sentences(answer).iter().any(|s| {
        has_phrase(s, &["denemedim", "denenmedi", "test etmedim", "test edilmedi", "çaliştirmadim", "çaliştirilmadi", "sinamadim", "sinanmadi", "çaliştirdim diyemem", "test ettim diyemem", "not tested", "untested", "haven t tested", "haven t run", "did not run", "didn t run"])
    })
}

/// Denemenin kendisi için yazılan dosya: iş sayılmaz, denenmesi de istenmez.
pub(super) fn is_trial_file(path: &Path) -> bool {
    let name = path.file_stem().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let parent = path.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    path.components().any(|c| c.as_os_str() == TRIAL_DIR)
        || matches!(parent.as_str(), "tests" | "__tests__")
        || name.starts_with("test_")
        || name.ends_with("_test")
        || name.ends_with(".test")
        || name.ends_with(".spec")
}

/// Yazma aracı yerine komutla değiştirilen kod dosyalarının adları: yazan sözden sonraki ilk değer. Değişkenle verilen
/// ad bilinemez.
pub(super) fn files_written_by(command: &str) -> Vec<String> {
    written_targets(command).iter().map(|t| t.rsplit(['/', '\\']).next().unwrap_or(t).to_string()).collect()
}

/// Aynı dosyaların komutta yazıldığı hâliyle yolları.
pub(super) fn written_targets(command: &str) -> Vec<String> {
    let spaced = command.replace(">>", ">").replace('>', " > ");
    let mut tokens = spaced.split(|c: char| c.is_whitespace() || "\"'();|,".contains(c)).filter(|t| !t.is_empty());
    let mut names = Vec::new();
    while let Some(token) = tokens.next() {
        if !matches!(token.to_lowercase().as_str(), ">" | "set-content" | "add-content" | "out-file") {
            continue;
        }
        let Some(target) = tokens.by_ref().find(|t| !t.starts_with('-')) else { break };
        let path = Path::new(target);
        if is_code(path) && !is_trial_file(path) {
            names.push(target.to_string());
        }
    }
    names.sort();
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    use super::super::command_read::{seen, Use};
    use super::*;

    #[test]
    fn words_of_the_request_are_read_in_turkish() {
        let read = Asked::read;
        assert!(read("Hatayı DÜZELT").fix && read("sepet ÇALIŞMIYOR").fix && read("fix the bug").fix);
        assert!(read("SAĞLAM olsun").thorough && read("iyice test et").thorough);
        assert!(read("Hızlıca yap").quick && read("test etme, yaz geç").no_tests);
        assert!(!read("test etmeyi unutma").no_tests, "tersini söylüyor");
        assert_eq!(read("bana bir sepet yaz"), Asked::default());
    }

    #[test]
    fn a_trial_claim_is_recognised_and_its_denial_is_not() {
        for yes in ["Yazdım ve test ettim.", "Çalıştırdım, sonuç 5.", "All tests passed."] {
            assert!(claims_trial(yes), "{yes}");
        }
        for no in ["Yazdım, denemedim.", "Test etmedim.", "Denenmedi.", "Testleri sen çalıştırmalısın."] {
            assert!(!claims_trial(no), "{no}");
        }
    }

    #[test]
    fn showing_a_file_is_not_running_it() {
        let p = Path::new("kodlar/sepet.py");
        for yes in ["python kodlar\\sepet.py", "python -c \"import sepet; sepet.x()\"", "cd kodlar; python sepet.py"] {
            assert_eq!(seen(yes, p).use_, Use::Ran, "{yes}");
        }
        assert_eq!(files_written_by("(Get-Content a.py) -replace 'x','y' | Set-Content a.py"), ["a.py"]);
        assert_eq!(files_written_by("'x' | Out-File -FilePath C:\\is\\b.ps1; echo y >c.py"), ["b.ps1", "c.py"]);
        assert!(files_written_by("python a.py > cikti.txt").is_empty());
        assert!(files_written_by("python a.py").is_empty());
        for no in ["Get-Content sepet.py", "python sepetim.py", "dir"] {
            assert_eq!(seen(no, p).use_, Use::No, "{no}");
        }
        assert!(is_trial_file(Path::new("x/.minus-deneme/b/a.py")) && is_trial_file(Path::new("test_a.py")) && !is_trial_file(Path::new("testere.py")) && !is_trial_file(Path::new("D:/test/app/a.py")));
    }
}
