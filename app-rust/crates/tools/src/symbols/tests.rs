use super::*;

const OPEN: &(dyn Fn(&Path) -> bool + Sync) = &|_| false;

fn refs_of(root: &Path, name: &str) -> Vec<Reference> {
    find_references(root, name, OPEN).unwrap().items
}

fn find(root: &Path, name: &str) -> Vec<Symbol> {
    find_symbol(root, name, OPEN).unwrap().items
}

fn make_temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "minus_sym_{tag}_{}_{}",
        std::process::id(),
        tick()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn symbols_rust_all_cases() {
    let dir = make_temp_dir("rust");
    let file = dir.join("çalışma_örnek.rs");
    let code = r#"
// fn fake_in_comment() {}
/* struct FakeBlockComment {} */
pub const MAX_ITEMS: usize = 42;
pub type AliasId = u64;

pub struct Engine {
    pub count: usize,
}

pub enum Mode {
    Fast,
    Safe,
}

pub trait Runner {
    fn run_step(&self);
}

impl Engine {
    pub fn compute_total(
        &self,
        a: usize,
        b: usize,
    ) -> usize {
        let s = "fn fake_in_string() {}";
        let _ = s;
        a + b + self.count
    }
}

pub fn top_helper(e: &Engine) -> usize {
    e.compute_total(1, 2)
}
"#;
    fs::write(&file, code).unwrap();
    let syms = outline(&file).unwrap();
    let names: Vec<&str> = syms.iter().map(|s| s.name.as_str()).collect();
    assert!(names.contains(&"MAX_ITEMS"));
    assert!(names.contains(&"AliasId"));
    assert!(names.contains(&"Engine"));
    assert!(names.contains(&"Mode"));
    assert!(names.contains(&"Runner"));
    assert!(names.contains(&"run_step"));
    assert!(names.contains(&"compute_total"));
    assert!(names.contains(&"top_helper"));
    assert!(!names.contains(&"fake_in_comment"));
    assert!(!names.contains(&"FakeBlockComment"));
    assert!(!names.contains(&"fake_in_string"));

    let method = syms.iter().find(|s| s.name == "compute_total").unwrap();
    assert_eq!(method.kind, SymbolKind::Method);
    assert_eq!(method.parent.as_deref(), Some("Engine"));
    assert!(method.end_line > method.line);

    let refs = refs_of(&dir, "compute_total");
    assert_eq!(refs.len(), 2);
    assert!(refs.iter().any(|r| r.is_definition));
    assert!(refs.iter().any(|r| !r.is_definition));
    assert!(refs_of(&dir, "fake_in_comment").is_empty());
    assert!(refs_of(&dir, "fake_in_string").is_empty());

    // Yarım kalmış (sözdizimi bozuk) dosya
    let broken = dir.join("bozuk.rs");
    fs::write(&broken, "pub fn intact_fn() -> i32 { 1 }\npub fn broken_fn(a: i32 {\n").unwrap();
    let broken_syms = outline(&broken).unwrap();
    assert!(broken_syms.iter().any(|s| s.name == "intact_fn"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn symbols_python_all_cases() {
    let dir = make_temp_dir("python");
    let file = dir.join("modül_çözüm.py");
    let code = r#"
# def fake_py_comment():
MAX_RETRIES = 3

class Worker:
    def process_item(
        self,
        item,
        flag=True,
    ):
        text = "def fake_py_string(): pass"
        return item

def run_worker():
    w = Worker()
    return w.process_item(1)
"#;
    fs::write(&file, code).unwrap();
    let syms = outline(&file).unwrap();
    let names: Vec<&str> = syms.iter().map(|s| s.name.as_str()).collect();
    assert!(names.contains(&"MAX_RETRIES"));
    assert!(names.contains(&"Worker"));
    assert!(names.contains(&"process_item"));
    assert!(names.contains(&"run_worker"));
    assert!(!names.contains(&"fake_py_comment"));
    assert!(!names.contains(&"fake_py_string"));

    let method = syms.iter().find(|s| s.name == "process_item").unwrap();
    assert_eq!(method.kind, SymbolKind::Method);
    assert_eq!(method.parent.as_deref(), Some("Worker"));

    let refs = refs_of(&dir, "process_item");
    assert_eq!(refs.len(), 2);
    assert!(refs.iter().any(|r| r.is_definition));
    assert!(refs.iter().any(|r| !r.is_definition));

    let broken = dir.join("bozuk.py");
    fs::write(&broken, "def ok_py():\n    return 1\ndef broken_py(a, :\n").unwrap();
    let broken_syms = outline(&broken).unwrap();
    assert!(broken_syms.iter().any(|s| s.name == "ok_py"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn symbols_javascript_all_cases() {
    let dir = make_temp_dir("js");
    let file = dir.join("şablon_işleyici.js");
    let code = r#"
// function fakeJsComment() {}
const API_LIMIT = 50;

class Store {
    fetchData(
        id,
        opts
    ) {
        const msg = "function fakeJsString() {}";
        return id;
    }
}

export const formatLabel = (
    name
) => name.trim();

function callAll(s) {
    return s.fetchData(1, {});
}
"#;
    fs::write(&file, code).unwrap();
    let syms = outline(&file).unwrap();
    let names: Vec<&str> = syms.iter().map(|s| s.name.as_str()).collect();
    assert!(names.contains(&"API_LIMIT"));
    assert!(names.contains(&"Store"));
    assert!(names.contains(&"fetchData"));
    assert!(names.contains(&"formatLabel"));
    assert!(names.contains(&"callAll"));
    assert!(!names.contains(&"fakeJsComment"));
    assert!(!names.contains(&"fakeJsString"));

    let method = syms.iter().find(|s| s.name == "fetchData").unwrap();
    assert_eq!(method.kind, SymbolKind::Method);
    assert_eq!(method.parent.as_deref(), Some("Store"));

    let refs = refs_of(&dir, "fetchData");
    assert_eq!(refs.len(), 2);
    assert!(refs.iter().any(|r| r.is_definition));
    assert!(refs.iter().any(|r| !r.is_definition));

    let broken = dir.join("bozuk.js");
    fs::write(&broken, "function okJs() { return 1; }\nfunction badJs( {\n").unwrap();
    assert!(outline(&broken).unwrap().iter().any(|s| s.name == "okJs"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn symbols_typescript_and_tsx_all_cases() {
    let dir = make_temp_dir("ts");
    let ts_file = dir.join("servis_özel.ts");
    let ts_code = r#"
// interface FakeTsComment {}
export interface UserRecord {
    id: string;
}
export type UserId = string;
export enum Role {
    Admin,
    Guest,
}
export class UserService {
    findById(
        id: UserId,
    ): UserRecord | null {
        const s = "class FakeTsString {}";
        return null;
    }
}
"#;
    fs::write(&ts_file, ts_code).unwrap();
    let syms = outline(&ts_file).unwrap();
    let names: Vec<&str> = syms.iter().map(|s| s.name.as_str()).collect();
    assert!(names.contains(&"UserRecord"));
    assert!(names.contains(&"UserId"));
    assert!(names.contains(&"Role"));
    assert!(names.contains(&"UserService"));
    assert!(names.contains(&"findById"));
    assert!(!names.contains(&"FakeTsComment"));
    assert!(!names.contains(&"FakeTsString"));
    let method = syms.iter().find(|s| s.name == "findById").unwrap();
    assert_eq!(method.kind, SymbolKind::Method);
    assert_eq!(method.parent.as_deref(), Some("UserService"));

    let tsx_file = dir.join("bileşen_ğ.tsx");
    let tsx_code = r#"
export function CardView(
    props: { title: string }
) {
    return <div>{props.title}</div>;
}
"#;
    fs::write(&tsx_file, tsx_code).unwrap();
    let tsx_syms = outline(&tsx_file).unwrap();
    assert!(tsx_syms.iter().any(|s| s.name == "CardView" && s.kind == SymbolKind::Fn));

    let broken = dir.join("bozuk.ts");
    fs::write(&broken, "export type GoodType = number;\nexport interface BadIface {\n").unwrap();
    assert!(outline(&broken).unwrap().iter().any(|s| s.name == "GoodType"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn symbols_csharp_all_cases() {
    let dir = make_temp_dir("csharp");
    let file = dir.join("oyuncu_çizim.cs");
    let code = r#"
// class FakeCsComment {}
public interface IMovable {
    void Move();
}

public class Player : IMovable {
    public const int MaxHp = 100;

    public void Move(
        float dx,
        float dy
    ) {
        var s = "void FakeCsString() {}";
    }

    public void Tick() {
        Move(1f, 2f);
    }
}
"#;
    fs::write(&file, code).unwrap();
    let syms = outline(&file).unwrap();
    let names: Vec<&str> = syms.iter().map(|s| s.name.as_str()).collect();
    assert!(names.contains(&"IMovable"));
    assert!(names.contains(&"Player"));
    assert!(names.contains(&"MaxHp"));
    assert!(names.contains(&"Move"));
    assert!(names.contains(&"Tick"));
    assert!(!names.contains(&"FakeCsComment"));
    assert!(!names.contains(&"FakeCsString"));

    let m = syms
        .iter()
        .find(|s| s.name == "Move" && s.parent.as_deref() == Some("Player"))
        .unwrap();
    assert_eq!(m.kind, SymbolKind::Method);

    let refs = refs_of(&dir, "Move");
    assert!(refs.iter().any(|r| r.is_definition));
    assert!(refs.iter().any(|r| !r.is_definition));

    let broken = dir.join("bozuk.cs");
    fs::write(&broken, "public class GoodCs { public void Ok() {} }\npublic class BadCs {\n").unwrap();
    assert!(outline(&broken).unwrap().iter().any(|s| s.name == "GoodCs"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn symbols_go_all_cases() {
    let dir = make_temp_dir("go");
    let file = dir.join("sunucu_şube.go");
    let code = r#"
package main

// func FakeGoComment() {}
const DefaultPort = 8080

type Server struct {
    Addr string
}

type Handler interface {
    Serve()
}

func (s *Server) Start(
    addr string,
) error {
    msg := "func FakeGoString() {}"
    _ = msg
    return nil
}

func main() {
    s := &Server{}
    _ = s.Start(":8080")
}
"#;
    fs::write(&file, code).unwrap();
    let syms = outline(&file).unwrap();
    let names: Vec<&str> = syms.iter().map(|s| s.name.as_str()).collect();
    assert!(names.contains(&"DefaultPort"));
    assert!(names.contains(&"Server"));
    assert!(names.contains(&"Handler"));
    assert!(names.contains(&"Start"));
    assert!(names.contains(&"main"));
    assert!(!names.contains(&"FakeGoComment"));
    assert!(!names.contains(&"FakeGoString"));

    let m = syms.iter().find(|s| s.name == "Start").unwrap();
    assert_eq!(m.kind, SymbolKind::Method);
    assert_eq!(m.parent.as_deref(), Some("Server"));

    let refs = refs_of(&dir, "Start");
    assert_eq!(refs.len(), 2);
    assert!(refs.iter().any(|r| r.is_definition));
    assert!(refs.iter().any(|r| !r.is_definition));

    let broken = dir.join("bozuk.go");
    fs::write(&broken, "package main\nfunc OkGo() {}\nfunc BadGo( {\n").unwrap();
    assert!(outline(&broken).unwrap().iter().any(|s| s.name == "OkGo"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn symbols_cache_invalidation_gitignore_empty_and_missing() {
    let dir = make_temp_dir("infra");

    // Boş klasör
    assert!(list_all_symbols(&dir, OPEN).unwrap().items.is_empty());
    assert!(find(&dir, "anything").is_empty());

    // Olmayan yol
    let missing = dir.join("olmayan_yol_xyz");
    assert!(outline(&missing).is_err());
    assert!(find_symbol(&missing, "x", OPEN).is_err());
    assert!(find_references(&missing, "x", OPEN).is_err());

    // .gitignore kuralı
    fs::write(dir.join(".gitignore"), "ignored_dir/\n*.gen.rs\n").unwrap();
    fs::create_dir_all(dir.join("ignored_dir")).unwrap();
    fs::write(dir.join("ignored_dir").join("skip.rs"), "pub fn hidden_fn() {}").unwrap();
    fs::write(dir.join("auto.gen.rs"), "pub fn gen_fn() {}").unwrap();
    let active = dir.join("active.rs");
    fs::write(&active, "pub fn alpha_one() {}\npub fn alpha_two() {}\npub fn my_alpha_end() {}\n").unwrap();

    let all = list_all_symbols(&dir, OPEN).unwrap().items;
    assert!(all.iter().any(|s| s.name == "alpha_one"));
    assert!(!all.iter().any(|s| s.name == "hidden_fn"));
    assert!(!all.iter().any(|s| s.name == "gen_fn"));

    // Sıralama: tam ad > ad başı > içinde geçen (büyük/küçük harf duyarsız)
    let found = find(&dir, "ALPHA_ONE");
    assert_eq!(found[0].name, "alpha_one");
    let found2 = find(&dir, "alpha");
    assert_eq!(found2.len(), 3);
    assert!(found2[0].name.starts_with("alpha"));
    assert!(found2[1].name.starts_with("alpha"));
    assert_eq!(found2[2].name, "my_alpha_end");

    // Yakın ad önerisi
    let suggestions = suggest_symbols(&dir, "alpha_on", 3, OPEN);
    assert!(!suggestions.is_empty());
    assert_eq!(suggestions[0], "alpha_one");

    // Dosya değişince önbellek yenilenmeli (boyut + mtime değişir)
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&active, "pub fn alpha_one() {}\npub fn brand_new_symbol_after_edit() {}\n").unwrap();
    let refreshed = outline(&active).unwrap();
    assert!(refreshed.iter().any(|s| s.name == "brand_new_symbol_after_edit"));
    assert!(!refreshed.iter().any(|s| s.name == "alpha_two"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn symbols_performance_smoke() {
    // 2.000 satırlık dosyada file_outline hızı
    let dir = make_temp_dir("perf");
    let big = dir.join("big.rs");
    let mut src = String::with_capacity(64 * 1024);
    for i in 0..400 {
        src.push_str(&format!(
            "pub fn func_{i}(x: i32) -> i32 {{\n    let a = x + 1;\n    let b = a * 2;\n    let c = b - 3;\n    c\n}}\n"
        ));
    }
    assert!(src.lines().count() >= 2000);
    fs::write(&big, &src).unwrap();

    let t0 = Instant::now();
    let syms = outline(&big).unwrap();
    let outline_ms = t0.elapsed().as_millis();
    assert_eq!(syms.len(), 400);

    // Depo taraması (ilk ve ikinci arama)
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..");
    let t1 = Instant::now();
    let r1 = find(&repo_root, "analyze_project");
    let first_ms = t1.elapsed().as_millis();
    assert!(!r1.is_empty());

    let t2 = Instant::now();
    let r2 = find(&repo_root, "analyze_project");
    let second_ms = t2.elapsed().as_millis();
    assert_eq!(r1.len(), r2.len());

    eprintln!(
        "[symbols_perf] outline_2000_lines={}ms, repo_first_find={}ms, repo_second_find={}ms",
        outline_ms, first_ms, second_ms
    );
    let _ = fs::remove_dir_all(&dir);
}

/// Özyinelemeli gezinti bu dosyalarda yığını taşırır ve bütün programı kapatırdı.
#[test]
fn deeply_nested_code_does_not_overflow_the_stack() {
    let dir = make_temp_dir("derin");
    let (open, close) = ("[".repeat(20_000), "]".repeat(20_000));
    fs::write(dir.join("a.min.js"), format!("function derin() {{ return {open}hedef{close}; }}")).unwrap();
    fs::write(dir.join("b.py"), format!("def toplam():\n    return {}hedef", "hedef + ".repeat(20_000))).unwrap();
    let (root, done) = (dir.clone(), std::thread::Builder::new().stack_size(512 * 1024));
    done.spawn(move || {
        let started = Instant::now();
        assert_eq!(find(&root, "derin").len(), 1);
        let uses = refs_of(&root, "hedef");
        assert_eq!(uses.len(), 2);
        assert!(uses.iter().all(|r| r.text.contains("hedef") && r.text.chars().count() < 200));
        assert!(started.elapsed() < SCAN_BUDGET);
    }).unwrap().join().unwrap();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn short_forms_templates_and_private_members_count_as_uses() {
    let dir = make_temp_dir("kisa");
    fs::write(dir.join("a.js"), "const veri = 1;\nconst o = { veri };\nconst { veri: x } = o;\nconst s = `${veri} veri`;\nclass A { #veri = 2; oku() { return this.#veri; } }\n").unwrap();
    let lines: Vec<usize> = refs_of(&dir, "veri").iter().map(|r| r.line).collect();
    assert_eq!(lines, [1, 2, 3, 4, 5]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_name_that_differs_only_in_case_is_another_name() {
    let dir = make_temp_dir("harf");
    fs::write(dir.join("a.rs"), "struct Engine;\nfn f(engine: Engine) { let _ = engine; }\n").unwrap();
    assert_eq!(refs_of(&dir, "Engine").len(), 2);
    assert_eq!(refs_of(&dir, "engine").len(), 1);
    assert_eq!(refs_of(&dir, "ENGINE").len(), 2, "aynısı yoksa harf büyüklüğü önemsenmez");
    assert_eq!(find(&dir, "engine")[0].name, "Engine");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn inner_functions_statics_macros_and_old_encodings_are_found() {
    let dir = make_temp_dir("ic");
    fs::write(dir.join("a.rs"), "static SAYAC: u8 = 0;\nmacro_rules! yaz { () => {} }\nimpl<T> Kutu<T> {\n    fn dis(&self) {\n        fn ic() {}\n        ic();\n    }\n}\n").unwrap();
    // Windows-1254 ile yazılmış yorum (ş, ğ) UTF-8 değildir.
    fs::write(dir.join("b.cs"), b"// \xfe\xf0\npublic class Oyuncu { public void Vur() {} }\n").unwrap();
    let of = |name: &str| find(&dir, name).first().map(|s| (s.kind.as_str(), s.parent.as_deref().unwrap_or("").to_string()));
    assert_eq!(of("SAYAC"), Some(("const", String::new())));
    assert_eq!(of("yaz"), Some(("macro", String::new())));
    assert_eq!(of("dis"), Some(("method", "Kutu".into())));
    assert_eq!(of("ic"), Some(("fn", "dis".into())));
    assert_eq!(of("Vur"), Some(("method", "Oyuncu".into())));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn blocked_files_never_show_up_not_even_as_a_suggestion() {
    let dir = make_temp_dir("gizli");
    fs::write(dir.join("sir.py"), "def gizli_is(): pass\n").unwrap();
    let blocked: &(dyn Fn(&Path) -> bool + Sync) = &|p| p.ends_with("sir.py");
    assert!(find_symbol(&dir, "gizli_is", blocked).unwrap().items.is_empty());
    assert!(find_references(&dir, "gizli_is", blocked).unwrap().items.is_empty());
    assert!(suggest_symbols(&dir, "gizli", 3, blocked).is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_full_cache_drops_the_oldest_and_never_its_own_scan() {
    let one: Arc<[Symbol]> = symbols_in(Path::new("a.rs"), Lang::Rust, "fn a() {}").unwrap().into();
    let stamp = Stamp { modified: None, size: 1 };
    let mut cache = Cache::default();
    for (i, name) in ["a", "b", "c", "d"].into_iter().enumerate() {
        cache.put(name.into(), stamp, one.clone(), i as u64, 4);
    }
    assert!(cache.get(Path::new("a"), stamp, 10).is_some());
    cache.put("e".into(), stamp, one.clone(), 11, 4);
    assert!(cache.files.contains_key(Path::new("a")) && !cache.files.contains_key(Path::new("b")), "yeni kullanılan kalır");
    for name in ["f", "g", "h", "i", "j"] {
        cache.put(name.into(), stamp, one.clone(), 11, 4);
    }
    assert!(cache.files.contains_key(Path::new("e")) && cache.symbols == cache.files.len() && cache.symbols <= 4);
    assert!(cache.get(Path::new("e"), Stamp { modified: None, size: 2 }, 12).is_none(), "değişen dosya yeniden okunur");
}
