//! GGUF quant algılama, shard ayrıştırma ve Hugging Face önbellek dizini tarama yardımcıları.

use std::{env, path::PathBuf};
#[cfg(test)]
use std::{fs, path::Path};

pub fn detect_quant_from_name(name: &str) -> String {
    let upper = name.to_ascii_uppercase();
    for pat in [
        "IQ1_S", "IQ1_M", "IQ2_XXS", "IQ2_XS", "IQ2_S", "IQ2_M",
        "IQ3_XXS", "IQ3_XS", "IQ3_S", "IQ3_M", "IQ4_XS", "IQ4_NL",
        "Q2_K_XL", "Q2_K_L", "Q2_K_S", "Q2_K",
        "Q3_K_XL", "Q3_K_L", "Q3_K_M", "Q3_K_S", "Q3_K",
        "Q4_K_XL", "Q4_K_M", "Q4_K_S", "Q4_K", "Q4_0", "Q4_1",
        "Q5_K_XL", "Q5_K_M", "Q5_K_S", "Q5_K", "Q5_0", "Q5_1",
        "Q6_K_XL", "Q6_K", "Q8_K_XL", "Q8_0", "BF16", "F16", "FP16", "F32",
    ] {
        if upper.contains(pat) {
            return pat.to_string();
        }
    }
    "GGUF".to_string()
}

pub fn parse_gguf_shard_name(filename: &str) -> Option<(String, usize, usize)> {
    let lower = filename.to_ascii_lowercase();
    if !lower.ends_with(".gguf") {
        return None;
    }
    let stem = &filename[..filename.len() - 5];
    let lower_stem = &lower[..lower.len() - 5];
    let of_pos = lower_stem.rfind("-of-")?;
    let total_str = &stem[of_pos + 4..];
    if total_str.len() < 3 || !total_str.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let before_of = &stem[..of_pos];
    let dash_pos = before_of.rfind('-')?;
    let idx_str = &before_of[dash_pos + 1..];
    if idx_str.len() < 3 || !idx_str.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let idx = idx_str.parse::<usize>().ok()?;
    let total = total_str.parse::<usize>().ok()?;
    if total == 0 || idx == 0 || idx > total {
        return None;
    }
    Some((before_of[..dash_pos].to_string(), idx, total))
}

#[cfg(test)]
fn is_symlink_or_reparse(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

#[cfg(test)]
pub fn collect_files_recursive_bounded(
    dir: &Path,
    out: &mut Vec<(PathBuf, u64)>,
    depth: usize,
    max_depth: usize,
    max_files: usize,
) {
    if depth >= max_depth || out.len() >= max_files {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if out.len() >= max_files {
            break;
        }
        let p = entry.path();
        let Ok(meta) = fs::symlink_metadata(&p) else { continue };
        if is_symlink_or_reparse(&meta) {
            continue;
        }
        if meta.is_dir() {
            collect_files_recursive_bounded(&p, out, depth + 1, max_depth, max_files);
        } else if meta.is_file() {
            out.push((p, meta.len()));
        }
    }
}

pub fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

pub fn find_hf_hub_dir() -> PathBuf {
    for var in ["HUGGINGFACE_HUB_CACHE", "HF_HUB_CACHE"] {
        if let Ok(v) = env::var(var) {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                let p = PathBuf::from(trimmed);
                if p.is_dir() {
                    return p;
                }
            }
        }
    }
    if let Ok(v) = env::var("HF_HOME") {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed).join("hub");
            if p.is_dir() {
                return p;
            }
        }
    }
    for home_var in ["USERPROFILE", "HOME"] {
        if let Ok(v) = env::var(home_var) {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                let p = PathBuf::from(trimmed)
                    .join(".cache")
                    .join("huggingface")
                    .join("hub");
                if p.is_dir() {
                    return p;
                }
            }
        }
    }
    for home_var in ["USERPROFILE", "HOME"] {
        if let Ok(v) = env::var(home_var) {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed)
                    .join(".cache")
                    .join("huggingface")
                    .join("hub");
            }
        }
    }
    std::env::temp_dir().join("huggingface").join("hub")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_quant_from_name_matches_known_and_fallback() {
        assert_eq!(detect_quant_from_name("Qwen3-30B-Q4_K_M.gguf"), "Q4_K_M");
        assert_eq!(detect_quant_from_name("model-q6_k_xl.gguf"), "Q6_K_XL");
        assert_eq!(detect_quant_from_name("deep-IQ4_XS.gguf"), "IQ4_XS");
        assert_eq!(detect_quant_from_name("plain-model.gguf"), "GGUF");
    }

    #[test]
    fn parse_gguf_shard_name_validates_bounds() {
        assert_eq!(
            parse_gguf_shard_name("qwen3-00001-of-00004.gguf"),
            Some(("qwen3".to_string(), 1, 4))
        );
        assert_eq!(parse_gguf_shard_name("qwen3-00000-of-00004.gguf"), None);
        assert_eq!(parse_gguf_shard_name("qwen3-00001-of-00000.gguf"), None);
        assert_eq!(parse_gguf_shard_name("qwen3-00005-of-00004.gguf"), None);
        assert_eq!(parse_gguf_shard_name("single-model.gguf"), None);
    }

    #[test]
    fn round2_rounds_to_two_decimals() {
        assert_eq!(round2(1.236), 1.24);
        assert_eq!(round2(0.0), 0.0);
    }

    #[test]
    fn collect_files_recursive_enforces_max_depth_and_file_cap() {
        let root = std::env::temp_dir().join(format!("minus_scan_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mut cur = root.clone();
        for d in 0..5 {
            cur = cur.join(format!("d{d}"));
            fs::create_dir_all(&cur).unwrap();
            fs::write(cur.join(format!("f{d}.bin")), b"x").unwrap();
        }
        let mut out = Vec::new();
        collect_files_recursive_bounded(&root, &mut out, 0, 2, 100);
        // depth 0 -> d0 (depth 1 -> f0.bin, d1 at depth 2 stops)
        assert_eq!(out.len(), 1);

        let mut capped = Vec::new();
        collect_files_recursive_bounded(&root, &mut capped, 0, 16, 2);
        assert_eq!(capped.len(), 2);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn find_hf_hub_dir_never_returns_hardcoded_serve_user_path() {
        let p = find_hf_hub_dir();
        let s = p.to_string_lossy().to_ascii_lowercase();
        if let Ok(up) = env::var("USERPROFILE")
            && !up.to_ascii_lowercase().contains(r"\users\serve") {
                assert!(!s.contains(r"c:\users\serve\.cache\huggingface\hub"));
            }
    }
}
