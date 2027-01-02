//! llama.cpp depolarının taranması.

use super::*;

/// 2. llama.cpp uyumlu modeller: `<hf_dir>/models--*`.
pub(super) fn add_llama_repos(hf_dir: &Path, ini_sections: &minus_core::IniSections, models: &mut Vec<Value>, mmprojs: &mut Vec<Value>, drafts: &mut Vec<Value>, other_repos: &mut Vec<Value>, matched_ini_sections: &mut std::collections::HashSet<String>) {
    for repo_dir in repo_dirs(hf_dir) {
        add_repo(repo_dir, ini_sections, models, mmprojs, drafts, other_repos, matched_ini_sections);
    }
}

fn repo_dirs(hf_dir: &Path) -> Vec<PathBuf> {
    let mut repos: Vec<PathBuf> = fs::read_dir(hf_dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            !is_symlink_or_junction(p) && p.is_dir() && p.file_name().and_then(|n| n.to_str()).is_some_and(|s| s.starts_with("models--"))
        })
        .collect();
    repos.sort();
    repos
}

#[allow(clippy::too_many_arguments)]
fn add_repo(repo_dir: PathBuf, ini_sections: &minus_core::IniSections, models: &mut Vec<Value>, mmprojs: &mut Vec<Value>, drafts: &mut Vec<Value>, other_repos: &mut Vec<Value>, matched_ini_sections: &mut std::collections::HashSet<String>) {
    let raw_name = repo_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    let repo_id = raw_name
        .strip_prefix("models--")
        .unwrap_or(&raw_name)
        .replace("--", "/");
    let scan_dir = {
        let snap = repo_dir.join("snapshots");
        if !is_symlink_or_junction(&snap) && snap.is_dir() {
            snap
        } else {
            repo_dir.clone()
        }
    };
    let mut files = Vec::new();
    collect_files_recursive_bounded(&scan_dir, &mut files, 0, MODEL_SCAN_MAX_DEPTH, MODEL_SCAN_MAX_FILES);

    let RepoFiles { total_repo_bytes, gguf_files, repo_mmprojs, has_shared_engram } = sort_repo_files(files, mmprojs, drafts, other_repos);

    let is_embed_repo = repo_id.to_ascii_lowercase().contains("bge-")
        || repo_id.to_ascii_lowercase().contains("embed");
    if gguf_files.is_empty() || is_embed_repo {
        other_repos.push(json!({
            "kind": if is_embed_repo { "embedding" } else { "repo" },
            "repo": repo_id,
            "path": repo_dir.to_string_lossy(),
            "size_gb": round2(total_repo_bytes as f64 / (1024.0 * 1024.0 * 1024.0))
        }));
        return;
    }

    for (prefix, (total_shards, shard_list)) in group_shards(gguf_files) {
        let group = ShardGroup { prefix, total_shards, shard_list, has_shared_engram };
        models.push(model_entry(group, &repo_id, &repo_mmprojs, ini_sections, matched_ini_sections));
    }
}

/// Bir depodaki dosyaların türüne göre ayrılmış hâli.
struct RepoFiles {
    total_repo_bytes: u64,
    gguf_files: Vec<(PathBuf, String, u64)>,
    repo_mmprojs: Vec<PathBuf>,
    has_shared_engram: bool,
}

fn sort_repo_files(files: Vec<(PathBuf, u64)>, mmprojs: &mut Vec<Value>, drafts: &mut Vec<Value>, other_repos: &mut Vec<Value>) -> RepoFiles {
    // Aynı dosya adını tekilleştir (symlink/snapshot tekrarı).
    let mut seen_fnames: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut total_repo_bytes: u64 = 0;
    let mut gguf_files: Vec<(PathBuf, String, u64)> = Vec::new();
    let mut repo_mmprojs: Vec<PathBuf> = Vec::new();
    let mut has_shared_engram = false;
    for (p, sz) in files {
        let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        let flower = fname.to_ascii_lowercase();
        let plower = p.to_string_lossy().to_ascii_lowercase();
        if !seen_fnames.insert(flower.clone()) {
            continue;
        }
        total_repo_bytes = total_repo_bytes.saturating_add(sz);
        // Ortak engram dosyalari (ör. engram/*.gguf_file veya *engram*.gguf) ayri/eksik model sayilmaz.
        if flower.contains("engram") || plower.contains("\\engram\\") || plower.contains("/engram/") {
            has_shared_engram = true;
            other_repos.push(json!({
                "kind": "engram (ortak)",
                "repo": fname,
                "path": p.to_string_lossy(),
                "size_gb": round2(sz as f64 / (1024.0 * 1024.0 * 1024.0))
            }));
            continue;
        }
        if flower.ends_with(".gguf") {
            if flower.contains("mmproj") {
                repo_mmprojs.push(p.clone());
                mmprojs.push(json!({
                    "name": fname,
                    "path": p.to_string_lossy(),
                    "size_mb": round2(sz as f64 / (1024.0 * 1024.0))
                }));
            } else if flower.starts_with("dflash") || flower.contains("draft") || plower.contains("\\mtp\\") || plower.contains("/mtp/") {
                drafts.push(json!({
                    "name": fname,
                    "path": p.to_string_lossy(),
                    "size_mb": round2(sz as f64 / (1024.0 * 1024.0))
                }));
            } else {
                gguf_files.push((p, fname, sz));
            }
        }
    }
    RepoFiles { total_repo_bytes, gguf_files, repo_mmprojs, has_shared_engram }
}

type ShardList = Vec<(usize, PathBuf, String, u64)>;

/// Parçalı GGUF'leri gruplar (ör. Qwen4-35B-A3B-UD-IQ1_S-00001-of-00002.gguf): ön ek → (parça sayısı, parçalar).
fn group_shards(gguf_files: Vec<(PathBuf, String, u64)>) -> BTreeMap<String, (usize, ShardList)> {
    let mut groups: BTreeMap<String, (usize, ShardList)> = BTreeMap::new();
    for (p, fname, sz) in gguf_files {
        if let Some((prefix, idx, total)) = parse_gguf_shard_name(&fname) {
            let entry = groups.entry(prefix).or_insert_with(|| (total, Vec::new()));
            entry.0 = entry.0.max(total);
            entry.1.push((idx, p, fname, sz));
        } else {
            let prefix = fname.strip_suffix(".gguf").unwrap_or(&fname).to_string();
            let entry = groups.entry(prefix).or_insert_with(|| (1, Vec::new()));
            entry.1.push((1, p, fname, sz));
        }
    }
    groups
}

struct ShardGroup {
    prefix: String,
    total_shards: usize,
    shard_list: ShardList,
    has_shared_engram: bool,
}

/// Bir parça grubunun model listesindeki kaydı.
fn model_entry(group: ShardGroup, repo_id: &str, repo_mmprojs: &[PathBuf], ini_sections: &minus_core::IniSections, matched_ini_sections: &mut std::collections::HashSet<String>) -> Value {
    let ShardGroup { prefix, total_shards, mut shard_list, has_shared_engram } = group;
    shard_list.sort_by_key(|(idx, _, _, _)| *idx);
    let present = shard_list.len();
    let uses_shared_engram = present == 1 && total_shards == 2 && has_shared_engram;
    let is_complete = present >= total_shards || uses_shared_engram;
    let group_bytes: u64 = shard_list.iter().map(|(_, _, _, sz)| *sz).sum();
    let first_path = shard_list[0].1.to_string_lossy().to_string();
    let quant = detect_quant_from_name(&prefix);

    let (in_ini, ini_cfg) = ini_match(ini_sections, &first_path, matched_ini_sections);

    let shards_label = if uses_shared_engram {
        "1/1 + ortak engram".to_string()
    } else {
        format!("{present}/{total_shards}")
    };

    json!({
        "id": in_ini.clone().unwrap_or_else(|| prefix.clone()),
        "name": prefix,
        "quant": quant,
        "repo": format!("llama.cpp · {repo_id}"),
        "provider": "llama.cpp",
        "in_ini": in_ini,
        "path": first_path,
        "missing_on_disk": false,
        "is_complete": is_complete,
        "size_gb": round2(group_bytes as f64 / (1024.0 * 1024.0 * 1024.0)),
        "shards": shards_label,
        "suggested_mmproj": mmproj_for(Path::new(&first_path), repo_mmprojs),
        "kind": "llm",
        "ini_config": ini_cfg
    })
}

/// Modelin `modeller.ini` içindeki bölümü: yol ya da dosya adı eşleşir.
fn ini_match(ini_sections: &minus_core::IniSections, first_path: &str, matched_ini_sections: &mut std::collections::HashSet<String>) -> (Option<String>, Value) {
    let first_norm = norm_path(first_path);
    let first_fname = Path::new(first_path).file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
        for (sec, kv) in ini_sections {
        if sec == "*" || sec.eq_ignore_ascii_case("strata") {
            continue;
        }
        let mp = kv.get("model").map(|s| s.as_str()).unwrap_or("");
        let mp_fname = Path::new(mp)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !mp.is_empty()
            && (norm_path(mp) == first_norm
                || (!first_fname.is_empty() && mp_fname == first_fname))
        {
            matched_ini_sections.insert(sec.clone());
            return (Some(sec.clone()), json!(kv));
        }
    }
    (None, json!({}))
}
