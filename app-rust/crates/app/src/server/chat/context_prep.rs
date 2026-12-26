use super::*;

pub(super) struct PreparedChat {
    pub(super) messages: Vec<Value>,
    pub(super) est_tokens: u64,
    pub(super) use_strata: bool,
    pub(super) backend_base: String,
    pub(super) request_model: String,
    pub(super) cloud_provider: Option<minus_agent::cloud::CloudProviderConfig>,
}

pub(super) async fn prepare_chat_context(
    state_bg: &Arc<AppState>,
    sid_bg: &str,
    content_bg: &str,
    image_data_url_bg: &str,
    active_model: &str,
) -> PreparedChat {
            let mut messages: Vec<Value> = Vec::new();
            let rules_txt = fs::read_to_string(&state_bg.paths.kurallar_md)
                .map(|r| truncate_utf8_chars(r.trim(), 8000))
                .unwrap_or_default();
            let agents_md = load_instruction_files(&state_bg.paths.data_dir, Some(&state_bg.paths.root));
            let start_ctx = build_session_start_context(&state_bg.paths.memory_db);
            let skill_catalog = build_skill_catalog(&state_bg.paths.skills_dir, 1200);
            let stable_start_ctx = match (start_ctx.is_empty(), skill_catalog.is_empty()) {
                (true, true) => String::new(),
                (false, true) => start_ctx,
                (true, false) => skill_catalog,
                (false, false) => format!("{start_ctx}\n\n{skill_catalog}"),
            };
            // TTFT-güvenli (450 ms zaman aşımı) hibrit vektör hafıza + 2-hop graf bağlamı
            let q_mem_emb: Option<Vec<f32>> = if !content_bg.trim().starts_with('/') && content_bg.trim().chars().count() >= 15 {
                tokio::time::timeout(
                    Duration::from_millis(450),
                    fetch_embeddings_smart(&state_bg.http, &state_bg.paths.data_dir, &[content_bg.to_string()]),
                )
                .await
                .ok()
                .and_then(|(mut vecs, _)| vecs.as_mut().and_then(|v| v.pop()))
            } else {
                None
            };
            let prompt_ctx = build_prompt_context_hybrid(
                &state_bg.paths.memory_db,
                &content_bg,
                q_mem_emb.as_deref(),
            );
            let skill_mentions = resolve_skill_mentions(&content_bg, &state_bg.paths.skills_dir);
            let skill_ctx = if skill_mentions.is_empty() {
                String::new()
            } else {
                skill_mentions
                    .iter()
                    .map(|(n, c)| format!("[YÜKLENEN @SKILL: {n}]\n{c}"))
                    .collect::<Vec<_>>()
                    .join("\n\n")
            };
            let skill_hint = if skill_mentions.is_empty() {
                suggest_matching_skill(&state_bg.paths.skills_dir, &content_bg)
                    .map(|s| format!("[ÖNERİLEN BECERİ: {s} — beceri_oku ile aç]"))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let rag_ctx = if !content_bg.trim().starts_with('/') && content_bg.trim().chars().count() >= 15 {
                let rag = RagStore::new(&state_bg.paths.data_dir);
                let hits = rag.search_fast_fts(&content_bg, 2);
                if hits.is_empty() {
                    String::new()
                } else {
                    let mut block = String::from("[MINUS RAG — İLGİLİ BELGELER]");
                    for h in hits {
                        let snippet = truncate_utf8_chars(h.content.trim(), 400);
                        let line = format!("\n- [{}] {snippet}", h.doc_path);
                        if block.chars().count() + line.chars().count() > 900 {
                            break;
                        }
                        block.push_str(&line);
                    }
                    block
                }
            } else {
                String::new()
            };
            let dynamic_snippets = [skill_ctx, skill_hint, rag_ctx]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n");
            // Çalışmalar klasör ağacını süreç başına 1 kez otomatik hazırla
            static WORKSPACE_DIRS_READY: std::sync::OnceLock<()> = std::sync::OnceLock::new();
            let calismalar_root = state_bg.paths.root.join("calismalar");
            WORKSPACE_DIRS_READY.get_or_init(|| {
                let _ = fs::create_dir_all(calismalar_root.join("sohbetler"));
            });
            let session_sandbox = session_sandbox_dir(&state_bg.paths.root, sid_bg)
                .unwrap_or_else(|| calismalar_root.join("genel"));
            let session_sandbox_str = session_sandbox.display().to_string();
            let tool_inst = format!("Çekirdek araçlar: powershell, run_background_job, view_background_job, list_background_jobs, stop_background_job, dosya_oku, dosya_duzenle, dosya_yaz, dosya_ara, dizin_listele, web_search, web_fetch_content, tarayici_kontrol, masaustu_kontrol, rag_search, hafiza_ara, hafiza_ekle, arac_bul, beceri_oku, todo_yonet. Uzman araçlar (uzman_arac_cagir ile çağır — şema sabit tutulur, KV-cache korunur): proje_analiz, ast_ara, beceri_olustur, sculta_cagir, unity_araclar, unity_cagir, mcp_listele, mcp_cagir, hafiza_guncelle, hafiza_graf_ekle, hafiza_graf_ara, hafiza_durum, not_listele, not_oku, not_yaz, list_sessions, read_session, directory_tree, rag_ingest, spawn_subagent, tarayici_ac, arac_yukle, beceri_ara. 3+ adımlı işlerde önce todo_yonet(islem='toplu_olustur', gorevler=[...]) ile ekranda görev listesi oluştur ve adımlar ilerledikçe todo_yonet(islem='guncelle', id, durum='devam'|'bitti') ile güncelle. Uzun süren komutlar ve sunucular için run_background_job / view_background_job / list_background_jobs / stop_background_job kullan. 60 saniyeyi aşan powershell komutları iptal edilmeden otomatik arka plana (job_id) geçer. Arka plan işlerinde recall aktiftir: iş bittiğinde sonuç sana kendiliğinden gelir; view_background_job ile döngüde bekleme, turu bitir. Windows masaüstü/uygulama kontrolünde daima masaustu_kontrol (Terminator MCP) kullan. Mevcut dosyaları değiştirirken dosya_duzenle kullan (UI otomatik renkli satır farkı/diff kartı gösterir), ararken dosya_ara veya ast_ara kullan. SOHBETE ÖZEL SANDBOX DOSYA DÜZENİ KURALI: Bu sohbete özel çalışma (sandbox) klasörün `{session_sandbox_str}` konumundadır. Kullanıcı başka bir klasör/yol açıkça belirtmediği sürece bu sohbette yeni oluşturduğun TÜM dosya, belge, kod, veri ve medyaları asla masaüstüne, proje köküne veya rastgele klasörlere dağıtma; daima `{session_sandbox_str}` içine türüne göre düzenli kaydet (`belgeler\\`, `kodlar\\`, `medya\\`, `veriler\\` — `dosya_yaz` üst klasörleri otomatik oluşturur). Kullanıcı bu sohbeti sildiğinde bu sandbox klasörünü de tek tıkla temizleyebilir. Zengin arayüz ve medya yeteneklerin: (1) Yerel görsel (.png/.jpg/.webp), etkileşimli 3B model (.glb/.gltf/.fbx/.obj/.stl — Three.js stüdyo görüntüleyici: wireframe, üçgen sayısı, animasyon oynatıcı, klasörde göster ve kullanıcının açıdan fotoğraf çekip sana göndermesi), ses (.wav/.mp3/.ogg), video (.mp4/.webm), PDF (.pdf) ve aranabilir/sıralanabilir veri tablosu (.csv/.json) dosyalarını sohbette Markdown ile ![Başlık](C:\\yol\\dosya.ext) şeklinde gösterebilir veya uzman_arac_cagir(tarayici_ac, {{url: 'C:\\yol\\dosya.ext'}}) ile sağdaki tarayıcıda açabilirsin. (2) Mimari/akış şemaları için ```mermaid kod bloğu, interaktif arayüz/grafikler için ```html veya ```svg kod bloğu, küçük veri tabloları için ```csv kod bloğu yazdığında arayüz bunları doğrudan sohbet içinde canlı çizim/önizleme/tablo olarak gösterir. (3) Kullanıcı sohbete sürükle-bırak ile 3B/medya/PDF/CSV/JSON dosyası bıraktığında dosya anında önizlenir ve tam yerel yolu sana otomatik iletilir. (4) Arayüzde ayrıca tur bazlı dosya değişiklik özeti + tek tık Geri Al (Undo), canlı hata raporunu tek tıkla sana gönderme, sohbet dallanması (Fork), yan yana model karşılaştırma, akışlı sesli yanıt (barge-in) ve `@sembol` ile odaklanmış kod bloğu ekleme özellikleri aktiftir.");
            // Prefix-Stable Prompt Caching: sabit önek system'de kalır; dinamik prompt_ctx, @skill ve fast-RAG blokları prefix_boundary sonrasına eklenir.
            let prompt_bundle = PrefixStablePrompt::build(
                &rules_txt,
                &agents_md,
                &stable_start_ctx,
                &tool_inst,
                &prompt_ctx,
                &dynamic_snippets,
            );
            if !prompt_bundle.system_prefix.is_empty() {
                messages.push(json!({ "role": "system", "content": prompt_bundle.system_prefix }));
            }
            let history = load_recent_session_messages(&state_bg.paths.session_db, &sid_bg, 48);
            for hm in history {
                messages.push(hm);
            }
            let wrapped_user = prompt_bundle.wrap_user_message(&content_bg);
            if !image_data_url_bg.is_empty() {
                let mut parts: Vec<Value> = Vec::new();
                if !wrapped_user.is_empty() {
                    parts.push(json!({ "type": "text", "text": wrapped_user }));
                }
                parts.push(json!({ "type": "image_url", "image_url": { "url": image_data_url_bg } }));
                messages.push(json!({ "role": "user", "content": parts }));
            } else {
                messages.push(json!({ "role": "user", "content": wrapped_user }));
            }

            let est_tokens = estimate_messages_tokens(&messages) as u64;
            let cloud_provider = minus_agent::cloud::get_active_cloud_provider(&state_bg.paths.data_dir);
            let prefer_strata = active_model.starts_with("strata-")
                || active_model.eq_ignore_ascii_case("strata")
                || !port_open(state_bg.paths.llama_port);
            let use_strata = cloud_provider.is_none() && prefer_strata && port_open(state_bg.paths.strata_port);
            let backend_base = if let Some(ref cp) = cloud_provider {
                cp.resolved_base_url()
            } else if use_strata {
                state_bg.paths.strata_base()
            } else {
                state_bg.paths.llama_base()
            };
            let request_model = if let Some(ref cp) = cloud_provider {
                cp.resolved_model()
            } else if use_strata {
                active_model.to_string()
            } else {
                let ini_raw = fs::read_to_string(&state_bg.paths.modeller_ini).unwrap_or_default();
                let sections = parse_ini_sections(&ini_raw);
                if sections.contains_key(active_model) && active_model != "strata" {
                    active_model.to_string()
                } else {
                    sections
                        .keys()
                        .find(|k| *k != "*" && *k != "strata")
                        .cloned()
                        .unwrap_or_else(|| active_model.to_string())
                }
            };
    PreparedChat {
        messages,
        est_tokens,
        use_strata,
        backend_base,
        request_model,
        cloud_provider,
    }
}
