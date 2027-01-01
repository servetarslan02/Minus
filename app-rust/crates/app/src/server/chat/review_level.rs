//! Biten işin ne kadar denetleneceğine sunucu karar verir; modele sorulmaz. Karar isteğin sözüne değil, önce turda
//! gerçekten olanlara bakar: sohbet, soru, arama, okuma, yazı ve küçük kod değişikliği hiç denetlenmez.

use std::path::Path;

/// Denemelerin yapılacağı klasörün adı; denetim açtıysa denetim bitince silinir.
pub(super) const TRIAL_DIR: &str = ".minus-deneme";

/// Bu kadar satıra kadar tek dosyalık değişiklik küçük iştir.
const SMALL_LINES: usize = 10;
/// Tek dosyada bundan çok kod yazıldıysa iş gerçek bir iştir.
const LARGE_LINES: usize = 40;
/// Son değişiklikten sonra bu kadar ayrı başarılı deneme yapılmışsa iş zaten denenmiştir.
const PROVEN_TRIALS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Level {
    /// Ek model çağrısı yok, kullanıcı hiçbir şey görmez.
    None,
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
            Self::Light => 3,
            Self::Thorough => 12,
        }
    }

    pub(super) fn max_time(self) -> std::time::Duration {
        std::time::Duration::from_secs(match self {
            Self::None => 0,
            Self::Light => 120,
            Self::Thorough => 480,
        })
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Light => "light",
            Self::Thorough => "thorough",
        }
    }
}

/// Turda olanların özeti.
#[derive(Clone, Debug, Default)]
pub(super) struct Facts {
    /// Değişen kod dosyaları (denemeler ve sınama dosyaları hariç).
    pub(super) code_files: usize,
    pub(super) code_lines: usize,
    /// Son kod değişikliğinden sonra o kodu çalıştırıp başarıyla biten farklı denemeler.
    pub(super) trials: usize,
    /// Ne olursa olsun söylenmesi gerekenler: başarısız son deneme, asılsız "test ettim", bozuk dosya.
    pub(super) faults: Vec<String>,
    /// İş küçük değilse istenen eksikler: hiç çalıştırılmamış kod gibi.
    pub(super) missing: Vec<String>,
}

pub(super) fn choose(request: &str, facts: &Facts) -> (Level, Vec<String>) {
    let asked = Asked::read(request);
    let small = facts.code_files <= 1 && facts.code_lines <= SMALL_LINES;
    let touched = facts.code_files > 0;
    let real = touched && (asked.thorough || (!small && (facts.code_lines > LARGE_LINES || facts.code_files > 1 || asked.fix)));
    if real && !asked.quick && !(facts.faults.is_empty() && facts.trials >= PROVEN_TRIALS) {
        return (Level::Thorough, [facts.faults.clone(), facts.missing.clone()].concat());
    }
    let mut gaps = facts.faults.clone();
    if !small && !asked.quick {
        gaps.extend(facts.missing.iter().cloned());
    }
    (if gaps.is_empty() { Level::None } else { Level::Light }, gaps)
}

/// Kullanıcının sözünden anlaşılanlar. Yalnızca seviyeyi ayarlar; kod değişmediyse hiçbiri denetim başlatmaz.
#[derive(Debug, Default, PartialEq, Eq)]
struct Asked {
    fix: bool,
    thorough: bool,
    quick: bool,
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
            fix: has_stem(&w, &["düzelt", "duzelt", "onar", "gider", "debug", "repair", "çalişmiyor", "calismiyor", "çöküyor", "cokuyor", "crash"]) || has_phrase(&w, &["fix", "bug", "hatayi çöz", "sorunu çöz"]),
            thorough: has_stem(&w, &["sağlam", "saglam", "yikici", "kusursuz", "thorough"])
                || has_phrase(&w, &["iyice test", "iyice dene", "her ihtimali", "her olasiliği", "tüm olasiliklari", "her durumu", "kapsamli test", "detayli test", "siki test", "siki denetle", "production ready"]),
            quick: has_stem(&w, &["hizlica", "hizlicana", "quickly"])
                || has_phrase(&w, &["test etme", "test etmeden", "testsiz", "deneme yapma", "denemeden", "denemene gerek", "test etmene gerek", "sadece yaz", "çaliştirma", "no tests", "just write"]),
        }
    }
}

/// İstek kod yazdırıyor ya da düzelttiriyor mu? Başta verilen kısa notun ölçüsüdür, denetim başlatmaz.
pub(super) fn asks_for_code(request: &str) -> bool {
    let (w, asked) = (words(request), Asked::read(request));
    if asked.quick || request.trim_end().ends_with('?') {
        return false;
    }
    let make = has_stem(&w, &["oluştur", "geliştir", "kodla", "refactor", "ekle", "taşi", "implement", "build", "create"]) || has_phrase(&w, &["yap", "yaz", "kur", "write", "make", "add"]);
    let code = has_stem(&w, &["uygulama", "program", "oyun", "api", "sunucu", "script", "betik", "modül", "fonksiyon", "işlev", "websit", "arayüz", "eklenti", "kodu", "app", "server", "function"])
        || has_phrase(&w, &["kod", "site", "sitesi", "bot"]);
    code && (make || asked.fix || asked.thorough)
}

/// Modelin yanıtı bir şeyin denendiğini söylüyor mu?
pub(super) fn claims_trial(answer: &str) -> bool {
    let w = words(answer);
    has_phrase(
        &w,
        &[
            "test ettim", "test edildi", "testleri geçti", "testler geçti", "testlerden geçti", "denedim", "denendi", "sinadim", "sinandi", "çaliştirdim", "çaliştirip", "doğruladim", "tested",
            "tests pass", "tests passed", "i ran", "verified",
        ],
    )
}

fn extension(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase()
}

/// Kendi başına ya da bir derleyiciyle çalıştırılabilen dosya.
pub(super) fn is_runnable(path: &Path) -> bool {
    matches!(
        extension(path).as_str(),
        "py" | "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "vue" | "ps1" | "psm1" | "bat" | "cmd" | "sh" | "rs" | "go" | "java" | "kt" | "cs" | "c" | "cpp" | "h" | "hpp" | "lua" | "php" | "rb" | "html" | "htm"
    )
}

pub(super) fn is_page(path: &Path) -> bool {
    matches!(extension(path).as_str(), "html" | "htm")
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

/// Sınama ya da derleme aracı; hangi dosyayı denediği komuttan anlaşılmaz.
pub(super) fn is_test_runner(command: &str) -> bool {
    let low = command.to_lowercase();
    ["pytest", "unittest", "cargo ", "npm test", "npm run", "npx ", "node --test", "dotnet ", "go test", "go build", "go run", "gradle", "mvn ", "tsc", "ctest", "msbuild", "invoke-pester", "make "].iter().any(|r| low.contains(r))
}

/// Komutun `;`, `|`, `&` ve satır sonuyla ayrılmış parçaları.
fn segments(command: &str) -> Vec<String> {
    command.to_lowercase().split([';', '|', '&', '\n']).map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// Komut bu dosyayı adıyla (ya da modül adıyla) çalıştırıyor mu? Gösteren, taşıyan, yazan, depoya ekleyen ya da yalnız
/// sözdizimine bakan parçalar sayılmaz.
pub(super) fn runs_file(command: &str, path: &Path) -> bool {
    const PASSIVE: [&str; 32] = [
        "get-content", "cat", "type", "gc", "dir", "ls", "get-childitem", "gci", "get-item", "select-string", "findstr", "rg", "copy-item", "cp", "copy", "move-item", "mv", "rename-item", "ren", "remove-item",
        "rm", "del", "set-content", "add-content", "out-file", "test-path", "echo", "write-output", "write-host", "git", "pip", "new-item",
    ];
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    !stem.is_empty()
        && segments(command).iter().any(|part| {
            let first = part.trim_start_matches(['(', ' ', '"']).split_whitespace().next().unwrap_or_default();
            !PASSIVE.contains(&first)
                && !["py_compile", "compileall", "--check", "-wc", "php -l"].iter().any(|c| part.contains(c))
                && part.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-').any(|w| w == stem)
        })
}

/// Yazma aracı yerine komutla değiştirilen kod dosyalarının adları: yazan sözden sonraki ilk değer. Değişkenle verilen
/// ad bilinemez.
pub(super) fn files_written_by(command: &str) -> Vec<String> {
    let spaced = command.replace(">>", ">").replace('>', " > ");
    let mut tokens = spaced.split(|c: char| c.is_whitespace() || "\"'();|,".contains(c)).filter(|t| !t.is_empty());
    let mut names = Vec::new();
    while let Some(token) = tokens.next() {
        if !matches!(token.to_lowercase().as_str(), ">" | "set-content" | "add-content" | "out-file") {
            continue;
        }
        let Some(target) = tokens.by_ref().find(|t| !t.starts_with('-')) else { break };
        let path = Path::new(target);
        if is_runnable(path) && !is_trial_file(path) {
            names.push(target.rsplit(['/', '\\']).next().unwrap_or(target).to_string());
        }
    }
    names.sort();
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_of_the_request_are_read_in_turkish() {
        let read = Asked::read;
        assert!(read("Hatayı DÜZELT").fix && read("sepet ÇALIŞMIYOR").fix && read("fix the bug").fix);
        assert!(read("SAĞLAM olsun").thorough && read("iyice test et").thorough);
        assert!(read("Hızlıca yap").quick && read("test etme, yaz geç").quick);
        assert!(!read("test etmeyi unutma").quick, "tersini söylüyor");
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
            assert!(runs_file(yes, p), "{yes}");
        }
        assert_eq!(files_written_by("(Get-Content a.py) -replace 'x','y' | Set-Content a.py"), ["a.py"]);
        assert_eq!(files_written_by("'x' | Out-File -FilePath C:\\is\\b.ps1; echo y >c.py"), ["b.ps1", "c.py"]);
        assert!(files_written_by("python a.py > cikti.txt").is_empty());
        assert!(files_written_by("python a.py").is_empty());
        for no in ["Get-Content sepet.py", "python sepetim.py", "dir"] {
            assert!(!runs_file(no, p), "{no}");
        }
        assert!(is_trial_file(Path::new("x/.minus-deneme/b/a.py")) && is_trial_file(Path::new("test_a.py")) && !is_trial_file(Path::new("testere.py")) && !is_trial_file(Path::new("D:/test/app/a.py")));
    }
}
