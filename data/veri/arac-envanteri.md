# Minus Araç Envanteri (2026-12-13)

Tekil araç sistemine (arac_bul/arac_yukle/arac_cagri) taşınacak TÜM araçların kaydı.
Kural: her araç bu tablodan silinmeden iş bitmiş sayılmaz. durum: BEKLIYOR -> TASINDI -> CANLI-TEST-OK

## A. docker-agent yerel primitifleri (MCP dışı, docker-agent kendi sunar — aynen kalır, kopya yok)
| # | araç | açıklama |
|---|------|----------|
| 1 | shell | PowerShell komut çalıştırma |
| 2 | run_background_job | arka plan işi |
| 3 | read_file | dosya oku |
| 4 | write_file | dosya yaz |
| 5 | edit_file | satır düzenleme |
| 6 | list_directory | klasör listele |
| 7 | directory_tree | ağaç görünümü |
| 8 | search_files_content | içerik ara |
| 9 | list_sessions | önceki sohbetler |
| 10 | read_session | sohbet oku |
| 11 | read_skill | skill oku |
| 12 | run_skill | skill çalıştır |
| 13 | search_tool | (yerel defer araması — yeni sistemde KULLANILMAZ, arac_bul var) |
| 14 | add_tool | (yerel defer yükleme — yeni sistemde KULLANILMAZ, arac_yukle var) |

Not: 13-14 çift başlılık yaratmasın diye yeni kurulumda araç setinden çıkarılıp
yerine tekil sistem (arac_bul/arac_yukle/arac_cagri) konur. create_todos/update_todos
tek `todo` aracında birleşir.

## B. Köprü (arac_sistemi/mcp_server.py) sabit açık araçları — 11
| # | araç | ns | açıklama |
|---|------|----|----------|
| 1 | arac_bul | cekirdek | FTS5/BM25 ile araç ara |
| 2 | arac_yukle | cekirdek | aracın tam şemasını context'e al |
| 3 | arac_cagri | cekirdek | aracı çağır (tek çağrı köprüsü) |
| 4 | arac_listele | cekirdek | namespace içindeki araç adları |
| 5 | beceri_ara | cekirdek | skill ara (progressive disclosure) |
| 6 | beceri_oku | cekirdek | skill içeriğini oku |
| 7 | todo | cekirdek | tek todo aracı (olustur/listele/guncelle/sil) |
| 8 | hafiza_ara | hafiza | (sabit) hafıza ara |
| 9 | hafiza_baglam | hafiza | (sabit) bağlam bloğu |
| 10 | hafiza_ekle | hafiza | (sabit) kalıcı kayıt |
| 11 | hafiza_durum | hafiza | (sabit) motor durumu |

## C. MCP sunucuları (hepsi tek köprüden; namespace'li)
### hafiza (jarvis_memory MCP — kendi sunucumuz, Minus-Memory/hafiza_mcp.py)
| # | araç | durum |
|---|------|-------|
| 1 | hafiza_ara | BEKLIYOR |
| 2 | hafiza_ekle | BEKLIYOR |
| 3 | hafiza_konsolide_et | BEKLIYOR |
| 4 | hafiza_baglam | BEKLIYOR |
| 5 | hafiza_arsivle | BEKLIYOR |
| 6 | hafiza_durum | BEKLIYOR |

### ekran (windows-mcp — bağımsız kopya: araclar\uv)
| # | araç | durum |
|---|------|-------|
| 1 | App | BEKLIYOR |
| 2 | Snapshot | BEKLIYOR |
| 3 | Screenshot | BEKLIYOR |
| 4 | Click | BEKLIYOR |
| 5 | Type | BEKLIYOR |
| 6 | Scroll | BEKLIYOR |
| 7 | Move | BEKLIYOR |
| 8 | Shortcut | BEKLIYOR |
| 9 | Wait | BEKLIYOR |

### web (duckduckgo MCP — bağımsız kopya)
| # | araç | durum |
|---|------|-------|
| 1 | search | BEKLIYOR |
| 2 | fetch_content | BEKLIYOR |

### tarayici (playwright MCP — bağımsız kopya: araclar\npm)
| # | araç | durum |
|---|------|-------|
| 1 | browser_navigate | BEKLIYOR |
| 2 | browser_snapshot | BEKLIYOR |
| 3 | browser_click | BEKLIYOR |
| 4 | browser_type | BEKLIYOR |
| 5 | browser_fill_form | BEKLIYOR |
| 6 | browser_press_key | BEKLIYOR |
| 7 | browser_take_screenshot | BEKLIYOR |
| 8 | browser_console_messages | BEKLIYOR |
| 9 | browser_wait_for | BEKLIYOR |
| 10 | browser_tabs | BEKLIYOR |
| 11 | browser_resize | BEKLIYOR |
| 12 | browser_hover | BEKLIYOR |
| 13 | browser_emulate_media | BEKLIYOR |
| 14 | browser_close | BEKLIYOR |

### hata (chrome-devtools MCP — bağımsız kopya)
| # | araç | durum |
|---|------|-------|
| 1 | navigate_page | BEKLIYOR |
| 2 | new_page | BEKLIYOR |
| 3 | list_pages | BEKLIYOR |
| 4 | list_console_messages | BEKLIYOR |
| 5 | get_console_message | BEKLIYOR |
| 6 | list_network_requests | BEKLIYOR |
| 7 | evaluate_script | BEKLIYOR |
| 8 | lighthouse_audit | BEKLIYOR |

### arayuz (shadcn MCP — bağımsız kopya)
| # | araç | durum |
|---|------|-------|
| 1 | search_items_in_registries | BEKLIYOR |
| 2 | view_items_in_registries | BEKLIYOR |
| 3 | get_item_examples_from_registries | BEKLIYOR |
| 4 | get_add_command_for_items | BEKLIYOR |

### dokuman (context7 MCP — bağımsız kopya)
| # | araç | durum |
|---|------|-------|
| 1 | resolve-library-id | BEKLIYOR |
| 2 | query-docs | BEKLIYOR |

### unity (unity_koprusu.py -> Unity MCP; Unity kapalıyken statik şema unity_araclar.json)
| # | araç | durum |
|---|------|-------|
| 1 | batch_execute | BEKLIYOR |
| 2 | execute_code | BEKLIYOR |
| 3 | execute_menu_item | BEKLIYOR |
| 4 | find_gameobjects | BEKLIYOR |
| 5 | find_in_file | BEKLIYOR |
| 6 | import_model | BEKLIYOR |
| 7 | import_model_file | BEKLIYOR |
| 8 | manage_animation | BEKLIYOR |
| 9 | manage_asset | BEKLIYOR |
| 10 | manage_build | BEKLIYOR |
| 11 | manage_camera | BEKLIYOR |
| 12 | manage_components | BEKLIYOR |
| 13 | manage_editor | BEKLIYOR |
| 14 | manage_gameobject | BEKLIYOR |
| 15 | manage_graphics | BEKLIYOR |
| 16 | manage_material | BEKLIYOR |
| 17 | manage_packages | BEKLIYOR |
| 18 | manage_physics | BEKLIYOR |
| 19 | manage_prefabs | BEKLIYOR |
| 20 | manage_probuilder | BEKLIYOR |
| 21 | manage_profiler | BEKLIYOR |
| 22 | manage_scene | BEKLIYOR |
| 23 | refresh_unity | BEKLIYOR |
| 24 | apply_text_edits | BEKLIYOR |
| 25 | create_script | BEKLIYOR |
| 26 | delete_script | BEKLIYOR |
| 27 | validate_script | BEKLIYOR |
| 28 | manage_script | BEKLIYOR |
| 29 | manage_script_capabilities | BEKLIYOR |
| 30 | get_sha | BEKLIYOR |
| 31 | manage_scriptable_object | BEKLIYOR |
| 32 | manage_shader | BEKLIYOR |
| 33 | manage_texture | BEKLIYOR |
| 34 | manage_tools | BEKLIYOR |
| 35 | manage_ui | BEKLIYOR |
| 36 | manage_vfx | BEKLIYOR |
| 37 | read_console | BEKLIYOR |
| 38 | run_tests | BEKLIYOR |
| 39 | get_test_job | BEKLIYOR |
| 40 | script_apply_edits | BEKLIYOR |
| 41 | set_active_instance | BEKLIYOR |
| 42 | unity_docs | BEKLIYOR |
| 43 | unity_reflect | BEKLIYOR |
| 44 | arac_yardim | BEKLIYOR |

## D. Web ajanının kendi 22 aracı (Minus-Web/lib/araclar.ts)
Web arayüzün iç应用 Implementasyonları; araç adları B ve C'deki MCP araçlarının
muadilleri (hafiza_*, not_*, todo_*, powershell, web_ara, sayfa_oku, dosya_*).
Yeni tekil sistemde web arayüzü bu MCP araçlarını köprünün aynı uçlarından
kullanacağı için ÇİFT KAYIT YOK; web-specific uçlar (oturum_*, sohbet_ara,
not_*) köprüye `notlar`/`oturum` namespace'i olarak taşınır:
| # | araç | ns | durum |
|---|------|----|-------|
| 1 | not_listele | notlar | BEKLIYOR |
| 2 | not_oku | notlar | BEKLIYOR |
| 3 | not_yaz | notlar | BEKLIYOR |
| 4 | oturum_listele | oturum | BEKLIYOR |
| 5 | oturum_oku | oturum | BEKLIYOR |
| 6 | sohbet_ara | oturum | BEKLIYOR |
(powershell->shell yerel; web_ara->web.search; sayfa_oku->web.fetch_content;
dosya_yaz/oku->yerel read/write; todo_*->tek todo; hafiza_gecici_ekle->hafiza_ekle)

## E. Skills (beceriler — kopyalanıp v2 indeksine girer)
19 benzersiz skill: kodlama, sistem-durumu, windows-bakim, uygulama-yonetimi,
dosya-duzenleme, guvenlik-kontrolu, ekran-otomasyonu, arayuz-tasarimi,
gorsel-bulma, unity, surum-kontrol, oyun-tasarim, kod-kurallari, test-dongusu,
yayin, varlik-bulma, uretim, animasyon, sinematik, efekt.
(kaynak: C:\Users\serve\Jarvis\beceriler — kopya: Minus\beceriler)

## TOPLAM
- Yerel primitif: 12 (search_tool/add_tool yeni sistemde devre dışı)
- Köprü sabit: 11 (bunların 6'sı hafıza, 5'i çekirdek)
- MCP (köprüden): 6+9+2+14+8+4+2+44+6 = 95
- Benzersiz toplam taşınan/canlı: 12 + 95 = 107 araç (web 22'si bunların muadili + 6 notlar/oturum ucu)
