---
name: cloudflare
description: Cloudflare hesabini (Workers, Pages, DNS, KV, D1, R2 ve tum REST API v4 uclari) yonetme, site yayinlama ve canli dogrulama.
metadata:
  version: "1.0"
---

# Cloudflare Yonetimi ve Site Yayinlama

## 1. Birincil Arac: `cloudflare` MCP Sunucusu
Tum Cloudflare islemlerini `cloudflare` MCP sunucusu uzerinden yap (kimlik bilgileri Windows ortam degiskenlerinden `CLOUDFLARE_API_TOKEN` / `JARVIS_CF_TOKEN` ve `CLOUDFLARE_ACCOUNT_ID` olarak otomatik okunur; anahtarlari asla sohbete yazma):
- **Hesap / Token Dogrulama:** `cf_verify_token`, `cf_list_accounts`, `cf_list_zones`
- **Workers Yayin & Yonetim:** `cf_workers_list`, `cf_worker_get`, `cf_worker_deploy` (ES Module `index.js`, `enable_subdomain: true` destekli), `cf_worker_delete`
- **Pages Projeleri:** `cf_pages_list_projects`, `cf_pages_list_deployments`, `cf_pages_create_project`
- **DNS Kayitlari:** `cf_dns_list`, `cf_dns_upsert`, `cf_dns_delete`
- **Depolama & Veritabani:** `cf_kv_list_namespaces`, `cf_kv_list_keys`, `cf_kv_get`, `cf_kv_put`, `cf_kv_delete`, `cf_d1_list_databases`, `cf_d1_query`, `cf_r2_list_buckets`
- **Tum Diger Cloudflare API Uclari:** `cf_api_request` (`{account_id}` yer tutucusu otomatik dolar; cache temizleme, WAF, SSL, route, custom domain, Workers AI vb.)

## 2. Statik Site Klasoru Yayinlama (Cloudflare Pages)
- Cok dosyalı statik derleme klasoru (`dist/` veya `build/`) yayinlanacaksa once `cf_pages_list_projects` ile proje adini dogrula; gerekirse `npx wrangler@4.177.0 pages deploy <dist_dir> --project-name <proje>` komutu ile yukle (ortam degiskenlerindeki `CLOUDFLARE_API_TOKEN` ve `CLOUDFLARE_ACCOUNT_ID` otomatik kullanilir).

## 3. Guvenlik Kurallari
- Silme (`cf_worker_delete`, `cf_dns_delete`, `cf_kv_delete`) veya canli uretim DNS/Worker degisikliklerinden once mevcut durumu listele ve kullanicinin hedefini netlestir.
- Token degerlerini asla dosyaya, koda veya sohbete yazma.
