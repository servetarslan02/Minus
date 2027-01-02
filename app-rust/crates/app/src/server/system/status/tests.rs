use super::*;

#[test]
fn validate_strata_proc_config_path_rejects_outside_and_non_json() {
    let tmp = std::env::temp_dir().join(format!(
        "minus_p23_3_outside_{}.json",
        std::process::id()
    ));
    let _ = fs::write(&tmp, r#"{"api_key":"secret"}"#);
    assert!(
        validate_strata_proc_config_path(&tmp.to_string_lossy()).is_none(),
        "Temp dizindeki rastgele JSON dosyası Strata kökü dışında olduğu için reddedilmeli"
    );
    let _ = fs::remove_file(&tmp);
    assert!(validate_strata_proc_config_path("").is_none());
    assert!(validate_strata_proc_config_path("C:\\Windows\\System32\\drivers\\etc\\hosts").is_none());
}
