//! Eski sohbet kayıtlarındaki Türkçe araç adlarını ve parametrelerini, geçmiş okunurken İngilizce karşılıklarına çevirir.
//! Yalnızca veri göçü içindir: araç çağrıları bu tabloyu kullanmaz, model yalnızca İngilizce adları görür.

use minus_core::tool_names as tool;
use serde_json::Value;

const TOOL_NAMES: &[(&str, &str)] = &[
    ("dosya_oku", tool::READ_FILE),
    ("dosya_duzenle", tool::EDIT_FILE),
    ("dosya_yaz", tool::WRITE_FILE),
    ("dosya_ara", tool::SEARCH_FILES),
    ("dizin_listele", tool::LIST_DIRECTORY),
    ("tarayici_kontrol", tool::BROWSER_CONTROL),
    ("tarayici_ac", "open_browser"),
    ("masaustu_kontrol", tool::DESKTOP_CONTROL),
    ("ekran_ayar", "screen_config"),
    ("hafiza_ara", tool::MEMORY_SEARCH),
    ("hafiza_ekle", tool::MEMORY_ADD),
    ("hafiza_gecici_ekle", "memory_add_temp"),
    ("hafiza_guncelle", "memory_update"),
    ("hafiza_arsivle", "memory_archive"),
    ("hafiza_baglam", "memory_context"),
    ("hafiza_durum", "memory_status"),
    ("hafiza_konsolide_et", "memory_consolidate"),
    ("hafiza_graf_ara", "memory_graph_query"),
    ("hafiza_graf_ekle", "memory_graph_add"),
    ("arac_bul", tool::FIND_TOOL),
    ("arac_listele", "list_tools"),
    ("arac_yukle", "load_tool"),
    ("arac_cagri", "call_tool"),
    ("uzman_arac_cagir", tool::CALL_EXPERT_TOOL),
    ("beceri_ara", "search_skills"),
    ("beceri_oku", tool::READ_SKILL),
    ("beceri_olustur", "create_skill"),
    ("todo_yonet", tool::MANAGE_TODOS),
    ("todo", tool::MANAGE_TODOS),
    ("todo_listele", tool::MANAGE_TODOS),
    ("not_oku", "note_read"),
    ("not_yaz", "note_write"),
    ("not_listele", "notes_list"),
    ("not_ara", "note_search"),
    ("sohbet_ara", "session_search"),
    ("proje_analiz", "analyze_project"),
    ("ast_ara", "ast_search"),
    ("sculta_cagir", "call_sculta"),
    ("unity_araclar", "unity_tools"),
    ("unity_cagir", "call_mcp"),
    ("mcp_listele", "list_mcp"),
    ("mcp_cagir", "call_mcp"),
    ("todo_ekle", tool::MANAGE_TODOS),
    ("todo_guncelle", tool::MANAGE_TODOS),
    ("todo_sil", tool::MANAGE_TODOS),
    ("todo_temizle", tool::MANAGE_TODOS),
];

const ARG_NAMES: &[(&str, &str)] = &[
    ("sorgu", "query"),
    ("icerik", "content"),
    ("kategori", "category"),
    ("onem", "importance"),
    ("anahtar_kelimeler", "keywords"),
    ("ad", "name"),
    ("dosya", "file"),
    ("ek", "file"),
    ("ozne", "subject"),
    ("iliski", "relation"),
    ("nesne", "object"),
    ("guven", "confidence"),
    ("gecmis_dahil", "include_history"),
    ("arac", "tool"),
    ("argumanlar", "args"),
    ("aciklama", "description"),
    ("baslik", "title"),
    ("durum", "status"),
    ("gorevler", "tasks"),
    ("degistir", "replace"),
    ("sadece_bitenler", "only_done"),
    ("islem", "action"),
    ("komut", "command"),
    ("yol", "path"),
    ("hata", "error"),
];

fn lookup(table: &[(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table.iter().find(|(old, _)| *old == key).map(|(_, new)| *new)
}

fn rename_args(args: &mut Value) {
    let Some(obj) = args.as_object_mut() else { return };
    let old_keys: Vec<(String, &'static str)> =
        obj.keys().filter_map(|k| lookup(ARG_NAMES, k).map(|n| (k.clone(), n))).collect();
    for (old, new) in old_keys {
        if let Some(v) = obj.remove(&old) {
            obj.entry(new).or_insert(v);
        }
    }
}

fn rename_call(func: &mut Value) {
    let Some(new) = func.get("name").and_then(|v| v.as_str()).and_then(|n| lookup(TOOL_NAMES, n)) else {
        return;
    };
    func["name"] = Value::String(new.to_string());
    match func.get_mut("arguments") {
        Some(Value::String(raw)) => {
            if let Ok(mut parsed) = serde_json::from_str::<Value>(raw) {
                rename_args(&mut parsed);
                *raw = parsed.to_string();
            }
        }
        Some(args) => rename_args(args),
        None => {}
    }
}

/// Kayıtlı bir sohbet mesajındaki eski araç adlarını yerinde günceller; güncel kayıtlara dokunmaz.
pub fn upgrade_stored_message(msg: &mut Value) {
    match msg.get("role").and_then(|v| v.as_str()) {
        Some("assistant") => {
            for call in msg.get_mut("tool_calls").and_then(|v| v.as_array_mut()).into_iter().flatten() {
                if let Some(f) = call.get_mut("function") {
                    rename_call(f);
                }
            }
        }
        Some("tool") => {
            if let Some(new) = msg.get("name").and_then(|v| v.as_str()).and_then(|n| lookup(TOOL_NAMES, n)) {
                msg["name"] = Value::String(new.to_string());
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn old_history_is_upgraded_and_current_history_is_untouched() {
        let mut m = json!({"role": "assistant", "tool_calls": [{"id": "1", "function": {
            "name": "hafiza_ara", "arguments": "{\"sorgu\":\"rust\",\"limit\":3}"}}]});
        upgrade_stored_message(&mut m);
        assert_eq!(m["tool_calls"][0]["function"]["name"], "memory_search");
        let args: Value = serde_json::from_str(m["tool_calls"][0]["function"]["arguments"].as_str().unwrap()).unwrap();
        assert_eq!(args, json!({"query": "rust", "limit": 3}));
        let mut t = json!({"role": "tool", "name": "dosya_oku", "content": "x"});
        upgrade_stored_message(&mut t);
        assert_eq!(t["name"], "read_file");
        let current = json!({"role": "assistant", "tool_calls": [{"id": "1", "function": {
            "name": "call_mcp", "arguments": "{\"ad\":\"kalsın\"}"}}]});
        let mut same = current.clone();
        upgrade_stored_message(&mut same);
        assert_eq!(same, current);
    }
}
