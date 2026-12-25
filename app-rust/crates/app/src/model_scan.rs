//! GGUF quant algılama, shard ayrıştırma ve Hugging Face önbellek dizini tarama yardımcıları.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

pub fn detect_quant_from_name(name: &str) -> String {
    let upper = name.to_ascii_uppercase();
    for pat in [
        "IQ1_S", "IQ1_M", "IQ2_XXS", "IQ2_XS", "IQ2_S", "IQ2_M",
        "IQ3_XXS", "IQ3_XS", "IQ3_S", "IQ3_M", "IQ4_XS", "IQ4_NL",
        "Q2_K_S", "Q2_K", "Q3_K_S", "Q3_K_M", "Q3_K_L",
        "Q4_K_S", "Q4_K_M", "Q4_0", "Q4_1",
        "Q5_K_S", "Q5_K_M", "Q5_0", "Q5_1",
        "Q6_K_XL", "Q6_K", "Q8_0", "BF16", "F16", "FP16", "F32",
    ] {
        if upper.contains(pat) {
            return pat.to_string();
        }
    }
    "GGUF".to_string()
}

pub fn parse_gguf_shard_name(filename: &str) -> Option<(String, usize, usize)> {
    let stem = filename.strip_suffix(".gguf")?;
    let of_pos = stem.rfind("-of-")?;
    let total_str = &stem[of_pos + 4..];
    if total_str.len() < 4 || !total_str.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let before_of = &stem[..of_pos];
    let dash_pos = before_of.rfind('-')?;
    let idx_str = &before_of[dash_pos + 1..];
    if idx_str.len() < 4 || !idx_str.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let idx = idx_str.parse::<usize>().ok()?;
    let total = total_str.parse::<usize>().ok()?;
    if total == 0 || idx == 0 || idx > total {
        return None;
    }
    Some((before_of[..dash_pos].to_string(), idx, total))
}

pub fn collect_files_recursive(dir: &Path, out: &mut Vec<(PathBuf, u64)>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let p = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            collect_files_recursive(&p, out);
        } else if meta.is_file() {
            out.push((p, meta.len()));
        }
    }
}

pub fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

pub fn find_hf_hub_dir() -> PathBuf {
    if let Ok(v) = env::var("HF_HUB_CACHE") {
        let p = PathBuf::from(v);
        if p.is_dir() {
            return p;
        }
    }
    if let Ok(v) = env::var("USERPROFILE") {
        let p = PathBuf::from(v).join(".cache").join("huggingface").join("hub");
        if p.is_dir() {
            return p;
        }
    }
    PathBuf::from(r"C:\Users\serve\.cache\huggingface\hub")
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
}
