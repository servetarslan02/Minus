import React, { useEffect, useMemo, useRef, useState } from "react";
import { Check, Copy, KeyRound, Shield, Smartphone, Trash2 } from "lucide-react";
import qrcode from "qrcode-generator";
import { apiOk } from "../../api.js";
import { confirmAction } from "../../utils/confirmDialog.js";
import { connectLink, keyLabel, reachableAddress } from "../../utils/remoteAccess.js";
import { Badge, Button, FieldLabel, Panel } from "../ui.jsx";


function QrCode({ text }) {
  const { size, path } = useMemo(() => {
    const qr = qrcode(0, "M");
    qr.addData(text);
    qr.make();
    const count = qr.getModuleCount();
    let d = "";
    for (let y = 0; y < count; y++) for (let x = 0; x < count; x++) if (qr.isDark(y, x)) d += `M${x + 2} ${y + 2}h1v1h-1z`;
    return { size: count + 4, path: d };
  }, [text]);
  return (
    <svg viewBox={`0 0 ${size} ${size}`} role="img" aria-label="Telefonla okutulacak karekod" shapeRendering="crispEdges" className="w-44 h-44 rounded-lg shrink-0">
      <rect width={size} height={size} fill="#fff" />
      <path d={path} fill="#000" />
    </svg>
  );
}

function Row({ title, detail, children }) {
  return (
    <div className="flex items-center justify-between gap-3 px-3 py-2.5 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)]">
      <div className="min-w-0">
        <div className="text-[11.5px] font-medium">{title}</div>
        <div className="text-[10px] text-[var(--text-muted)]">{detail}</div>
      </div>
      {children}
    </div>
  );
}

/** Telefondan ya da başka bilgisayardan bağlanma: tek düğmeyle karekod, izinler ve kayıtlı anahtarlar. */
export default function V4RemotePanel({ toast, refreshTick, onStatusChange }) {
  const [remote, setRemote] = useState(null);
  const [tunnel, setTunnel] = useState(null);
  const [newKey, setNewKey] = useState("");
  const [busy, setBusy] = useState("");
  const [copied, setCopied] = useState("");
  const copyTimer = useRef(null);
  useEffect(() => () => clearTimeout(copyTimer.current), []);

  useEffect(() => {
    let live = true;
    Promise.all([apiOk("/api/remote/config"), apiOk("/api/remote/tunnel")])
      .then(([config, status]) => {
        if (!live) return;
        setRemote(config);
        setTunnel(status.running ? status.url : null);
      })
      .catch((e) => live && toast?.(`Uzaktan erişim ayarı okunamadı: ${e.message}`, "err"));
    return () => {
      live = false;
    };
  }, [refreshTick, toast]);

  const copy = async (text, id) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(id);
      clearTimeout(copyTimer.current);
      copyTimer.current = setTimeout(() => setCopied(""), 1500);
    } catch {
      toast?.("Panoya kopyalanamadı.", "err");
    }
  };

  const save = async (patch) => {
    const config = await apiOk("/api/remote/config", { method: "POST", body: JSON.stringify(patch) });
    setRemote(config);
    if (config.new_api_key) setNewKey(config.new_api_key);
    if (!config.enabled) {
      setTunnel(null);
      setNewKey("");
    }
    onStatusChange?.();
    return config;
  };

  const run = async (name, work) => {
    setBusy(name);
    try {
      await work();
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy("");
    }
  };

  const openTunnel = async () => {
    const started = await apiOk("/api/remote/tunnel/start", { method: "POST", timeoutMs: 600_000, body: "{}" });
    setTunnel(started.url);
  };

  const connectPhone = () =>
    run("phone", async () => {
      const config = await save({ enabled: true, generate_key: true, key_name: "Telefon" });
      if (!reachableAddress(config, tunnel)) await openTunnel();
    });

  const toggleLan = () =>
    run("lan", async () => {
      if (!remote.bind_lan) {
        const ok = await confirmAction({
          title: "Yerel Ağ Erişimi",
          description: "Aynı ağdaki cihazlar Minus'a erişim anahtarıyla bağlanabilir. Minus yeniden açılınca geçerli olur.",
          confirmText: "Aç",
        });
        if (!ok) return;
      }
      await save({ bind_lan: !remote.bind_lan });
    });

  const toggleTools = () =>
    run("tools", async () => {
      if (remote.disable_tools_remote) {
        const ok = await confirmAction({
          title: "Uzaktan Tam Kullanım",
          description: "Anahtarı olan cihaz mesaj yazabilir; model de bu bilgisayarda dosya değiştirip komut çalıştırabilir. Anahtarı yalnızca kendi cihazlarında kullan.",
          confirmText: "İzin Ver",
        });
        if (!ok) return;
      }
      await save({ disable_tools_remote: !remote.disable_tools_remote });
    });

  const revoke = (key) =>
    run("keys", async () => {
      const ok = await confirmAction({ title: "Anahtarı İptal Et", description: `${keyLabel(key)} bir daha bağlanamaz.`, confirmText: "İptal Et", tone: "danger" });
      if (!ok) return;
      await save({ revoke_key: key.id });
      setNewKey("");
    });

  const address = reachableAddress(remote, tunnel);
  const link = address && newKey ? connectLink(address, newKey) : "";
  const waiting = Boolean(busy) || !remote;

  return (
    <Panel className="@3xl:col-span-5 p-4 space-y-3.5">
      <div className="flex items-center justify-between gap-2 min-h-[32px]">
        <div className="flex items-center gap-2.5 min-w-0">
          <span className="w-8 h-8 rounded-xl bg-[var(--warning-soft)] border border-[var(--warning-border)] flex items-center justify-center shrink-0">
            <Shield className="w-4 h-4 text-[var(--warning-text)]" />
          </span>
          <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate">Uzaktan Erişim</h3>
        </div>
        <Badge tone={remote?.enabled ? "success" : "neutral"} className="shrink-0">{remote?.enabled ? "Açık" : "Kapalı"}</Badge>
      </div>

      <div className="space-y-2.5">
        <div className="p-3 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] space-y-3">
          <div className="flex items-center justify-between gap-3">
            <div className="min-w-0">
              <div className="text-[11.5px] font-medium">Telefonla bağlan</div>
              <div className="text-[10px] text-[var(--text-muted)]">Karekodu okut, anahtar yazmana gerek kalmaz</div>
            </div>
            <Button size="xs" variant="accentSoft" disabled={waiting} onClick={connectPhone} className="!h-8 !rounded-xl shrink-0">
              <Smartphone className="w-3.5 h-3.5" />
              {busy === "phone" ? "Hazırlanıyor…" : link ? "Yeni Karekod" : "Bağlan"}
            </Button>
          </div>
          {link && (
            <div className="flex flex-wrap items-start gap-3">
              <QrCode text={link} />
              <div className="flex-1 min-w-[150px] space-y-2 text-[10.5px] text-[var(--text-secondary)]">
                <p>Bu kod erişim anahtarını içerir, başkasına gösterme. Sayfadan çıkınca bir daha görünmez.</p>
                {remote.disable_tools_remote && <p className="text-[var(--warning-text)]">Şu an telefondan yalnızca okunur. Mesaj yazmak için aşağıdan tam kullanımı aç.</p>}
                <Button size="xs" variant="secondary" onClick={() => copy(link, "link")} className="!h-8 !rounded-xl">
                  {copied === "link" ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />} Bağlantıyı Kopyala
                </Button>
              </div>
            </div>
          )}
        </div>

        {remote?.enabled && (
          <Row title="Uzaktan erişim" detail={address || "Adres yok: tüneli aç ya da yerel ağı kullan"}>
            <Button size="xs" variant="danger" disabled={waiting} onClick={() => run("off", () => save({ enabled: false, bind_lan: false }))} className="!h-8 !rounded-xl shrink-0">
              Tümünü Kapat
            </Button>
          </Row>
        )}

        <Row title="Uzaktan tam kullanım" detail={remote?.disable_tools_remote === false ? "Mesaj yazılabilir, araçlar çalışır" : "Uzaktan yalnızca okunur"}>
          <Button size="xs" variant="secondary" disabled={waiting} onClick={toggleTools} className="!h-8 !rounded-xl shrink-0">
            {remote?.disable_tools_remote === false ? "Kapat" : "Aç"}
          </Button>
        </Row>

        <Row title="İnternet tüneli (Cloudflare)" detail={tunnel || (busy === "tunnel" ? "Açılıyor, ilk seferde Cloudflare programı iner (55 MB)" : "Kapalı")}>
          <Button
            size="xs"
            variant="secondary"
            disabled={waiting || (!tunnel && !remote?.enabled)}
            onClick={() => run("tunnel", tunnel ? async () => { await apiOk("/api/remote/tunnel/stop", { method: "POST", body: "{}" }); setTunnel(null); } : openTunnel)}
            className="!h-8 !rounded-xl shrink-0"
          >
            {busy === "tunnel" ? "Bekle…" : tunnel ? "Kapat" : "Aç"}
          </Button>
        </Row>

        <Row title="Yerel ağ (aynı Wi-Fi)" detail={`${remote?.bind_lan ? "Açık" : "Kapalı"}${remote?.restart_required ? ", Minus yeniden açılınca geçerli olur" : ""}`}>
          <Button size="xs" variant="secondary" disabled={waiting} onClick={toggleLan} className="!h-8 !rounded-xl shrink-0">
            {remote?.bind_lan ? "Kapat" : "Aç"}
          </Button>
        </Row>

        <div className="space-y-1.5">
          <FieldLabel right={remote?.key_count ? `${remote.key_count} kayıtlı` : undefined}>Erişim Anahtarları</FieldLabel>
          {newKey && (
            <div className="flex items-center gap-2">
              <input readOnly value={newKey} aria-label="Yeni anahtar" className="flex-1 min-w-0 ui-input !h-9 !rounded-xl font-mono text-[11px]" />
              <Button size="xs" variant="secondary" onClick={() => copy(newKey, "key")} title="Anahtarı kopyala" aria-label="Anahtarı kopyala" className="!h-9 !w-9 !p-0 !rounded-xl shrink-0">
                {copied === "key" ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />}
              </Button>
            </div>
          )}
          {(remote?.keys || []).map((key) => (
            <div key={key.id} className="flex items-center justify-between gap-2 pl-3 pr-1 py-1 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] text-[11px]">
              <span className="truncate">{keyLabel(key)}</span>
              <Button size="xs" variant="ghost" disabled={waiting} onClick={() => revoke(key)} title="Anahtarı iptal et" aria-label={`${keyLabel(key)} anahtarını iptal et`} className="!h-7 !w-7 !p-0 !rounded-lg shrink-0">
                <Trash2 className="w-3.5 h-3.5" />
              </Button>
            </div>
          ))}
          <Button size="xs" variant="secondary" disabled={waiting} onClick={() => run("keys", () => save({ generate_key: true, key_name: "Program" }))} className="!h-8 !rounded-xl">
            <KeyRound className="w-3.5 h-3.5" /> Başka Program İçin Anahtar Üret
          </Button>
        </div>
      </div>
    </Panel>
  );
}
