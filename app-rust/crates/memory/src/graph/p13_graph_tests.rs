use super::*;
use super::test_support::*;

#[test]
fn p13_graph_indexes_high_confidence_survival_recorded_at_and_single_query_stats() {
    let dir = std::env::temp_dir().join(format!("minus_p13_graph_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("graph.db");

    // 1. İlk yüksek güvenilirlikli kenarı ekle
    let (old_hi_id, sup) = upsert_memory_edge_scoped(&db, "Rust", "hedef", "Performans", 0.99, "projA").unwrap();
    assert_eq!(sup, 0);

    // 2. İndekslerin varlığını doğrula
    let conn = open_sqlite_ro(&db).unwrap();
    let idx_names: HashSet<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='index' AND tbl_name='memory_edges'")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .flatten()
        .collect();
    assert!(idx_names.contains("idx_memory_edges_ws_status"), "workspace index eksik: {idx_names:?}");
    assert!(idx_names.contains("idx_memory_edges_pred"), "predicate index eksik: {idx_names:?}");
    assert!(idx_names.contains("idx_memory_edges_status_conf_id"), "conf_id index eksik: {idx_names:?}");
    let rec_before: String = conn
        .query_row("SELECT recorded_at FROM memory_edges WHERE id = ?1", params![old_hi_id], |r| r.get(0))
        .unwrap();
    drop(conn);

    // 3. Aktif kenar tekilleştirmede recorded_at güncellenmeli
    std::thread::sleep(std::time::Duration::from_millis(15));
    let (dedup_id, sup2) = upsert_memory_edge_scoped(&db, "Rust", "hedef", "Performans", 0.99, "projA").unwrap();
    assert_eq!(dedup_id, old_hi_id);
    assert_eq!(sup2, 0);
    let rec_after: String = open_sqlite_ro(&db)
        .unwrap()
        .query_row("SELECT recorded_at FROM memory_edges WHERE id = ?1", params![old_hi_id], |r| r.get(0))
        .unwrap();
    assert_ne!(rec_before, rec_after, "Aktif dedup UPDATE recorded_at değerini yenilemeli");

    // 4. 620 adet düşük güvenilirlikli yeni kenar ekle (eski LIMIT 600 ORDER BY id DESC ile eski 0.99 kenar düşüyordu)
    with_db_write(&db, |c| {
        let tx = c.transaction()?;
        for i in 0..620 {
            let obj = format!("dusuk_hedef_{i}");
            tx.execute(
                "INSERT INTO memory_edges (subject, predicate, object, norm_subject, norm_predicate, norm_object, confidence, status, valid_from, valid_until, workspace, recorded_at)
                     VALUES ('Rust', 'hedef', ?1, 'rust', 'hedef', ?1, 0.2, 'active', '2026-01-01T00:00:00.000Z', NULL, 'proja', '2026-01-01T00:00:00.000Z')",
                params![obj],
            )?;
        }
        tx.commit()?;
        Ok(())
    })
    .unwrap();

    let hits = query_memory_edges_scoped(&db, "Rust hedef", false, 5, "projA");
    assert!(
        hits.iter().any(|h| h["id"] == json!(old_hi_id)),
        "Yüksek güvenilirlikli eski kenar 600 satır sınırı yüzünden düşmemeli: {hits:?}"
    );

    // 5. Superseded kenar + tek sorgulu memory_edge_stats doğrulaması
    let (_, sup3) = upsert_memory_edge_scoped(&db, "Motor", "durum", "aktif", 0.9, "projA").unwrap();
    assert_eq!(sup3, 0);
    let (_, sup4) = upsert_memory_edge_scoped(&db, "Motor", "durum", "bakim", 0.95, "projA").unwrap();
    assert_eq!(sup4, 1);
    let (active_cnt, sup_cnt) = memory_edge_stats(&db);
    assert_eq!(active_cnt, 622);
    assert_eq!(sup_cnt, 1);

    let _ = std::fs::remove_dir_all(&dir);
}
