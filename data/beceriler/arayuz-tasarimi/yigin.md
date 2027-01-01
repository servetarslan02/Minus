# Paket ve bileşen seçimi

Projede zaten bir seçim varsa o geçerlidir. Bu tablo yalnızca yeni proje içindir.

| İş | Kullan |
|---|---|
| Tek sayfalık basit site | Düz HTML ve CSS ya da Tailwind, Lucide SVG |
| Dashboard, uygulama, çok sayfa | Next.js (App Router, TypeScript), Tailwind, shadcn/ui |
| İkon | Lucide (`lucide-react`); tek set, tek çizgi kalınlığı |
| Yazı tipi | `next/font`, `subsets: ["latin", "latin-ext"]`. Araçta Geist ya da Inter olur; tanıtım sayfasında konuya uyan bir aile seç |
| Grafik | shadcn `chart` (Recharts) |
| Tablo | shadcn Data Table (TanStack Table) |
| Form | React Hook Form ve Zod (shadcn `form`) |
| Tema | `next-themes`, açık ve koyu |
| Açılır menü, pencere, bildirim | shadcn `dropdown-menu`, `dialog`, `drawer`, `sonner`. Kendin yazma: klavye ve odak yönetimi hazır gelir |
| Animasyon | CSS geçişi; yay, sürükleme ve çıkış animasyonu gerekirse Motion |
| Backend | Next.js route handler; ayrı servis gerekirse FastAPI ya da Axum. Veritabanı SQLite (ve Drizzle) |
| Giriş, kullanıcı | Auth.js gibi hazır çözüm. Parola ve oturum kodunu kendin yazma |
| Fotoğraf | Yer tutucu blok; gerçek fotoğraf için `gorsel-bulma` becerisi, yerel dosya olarak |

## shadcn
- Kökte `components.json` yoksa önce `npx shadcn@4.24.1 init`. O olmadan shadcn MCP hata verir.
- Bileşeni uydurma. `call_expert_tool(server: "shadcn", tool, args)` ile `search_items_in_registries`, `get_item_examples_from_registries`, `get_add_command_for_items` (shadcn/ui, Origin UI, Aceternity, React Bits kayıtları). Sunucu bağlı değilse `npx shadcn@4.24.1 add <bileşen>`.
- Dashboard'a sıfırdan başlama: önce `dashboard-01` gibi hazır bir bloğu ara, üstünde değiştir.
- Tanıtım sayfasına hareketli bileşen gerekirse `magicui` sunucusunda `listRegistryItems`, `getRegistryItem`. Sayfada en çok bir tane.

## Güncel belge
Next.js, Tailwind, Recharts, Motion gibi kütüphanelerin API'sinden emin değilsen yazmadan önce `call_expert_tool(server: "context7", tool: "resolve-library-id", args)`, sonra `query-docs`.

Yeni paket kurmadan önce projede aynı işi yapan bir paket olup olmadığına bak.

## Modern CSS
`@container`, CSS Grid `subgrid`, `clamp()` ile akışkan boyut, `color-mix()`, `:has()`, View Transitions. Bunlar yetiyorsa JavaScript ekleme. `100vh` yerine `100dvh`.
