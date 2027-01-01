import React, { useEffect, useMemo, useState } from "react";
import { Trash2 } from "lucide-react";
import qrcode from "qrcode-generator";
import { apiOk } from "../../api.js";
import { confirmAction } from "../../utils/confirmDialog.js";
import { connectLink, keyLabel, reachableAddress } from "../../utils/remoteAccess.js";
import { Button } from "../ui.jsx";
import { PanelButton } from "../SidePanel.jsx";
import { CopyButton, Module, Notice, Row, Switch } from "../settings/kit.jsx";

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

/** Telefondan ya da başka bilgisayardan bağlanma: tek düğmeyle karekod, izinler ve kayıtlı anahtarlar. */
export default function V4RemotePanel({ toast, onStatusChange }) {
  const [remote, setRemote] = useState(null);
  const [tunnel, setTunnel] = useState(null);
  const [newKey, setNewKey] = useState("");
  const [busy, setBusy] = useState("");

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
  }, [toast]);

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

  // İlk açılışta Cloudflare programı kendiliğinden iner; süre bu yüzden uzun.
  const openTunnel = async () => {
    const started = await apiOk("/api/remote/tunnel/start", { method: "POST", timeoutMs: 600_000, body: "{}" });
    setTunnel(started.url);
  };

  const connectPhone = () =>
    run("phone", async () => {
      const config = await save({ enabled: true, generate_key: true, key_name: "Telefon" });
      if (!reachableAddress(config, tunnel)) await openTunnel();
    });

  const toggleTunnel = () =>
    run("tunnel", async () => {
      if (!tunnel) {
        if (!remote.enabled) await save({ enabled: true, generate_key: !remote.key_count, key_name: "Program" });
        return openTunnel();
      }
      await apiOk("/api/remote/tunnel/stop", { method: "POST", body: "{}" });
      setTunnel(null);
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

  const fullUse = remote?.disable_tools_remote === false;
  const summary = !remote ? "Okunuyor" : !remote.enabled ? "Kapalı" : [tunnel && "İnternete açık", remote.active_bind_lan && "yerel ağa açık", fullUse ? "tam kullanım" : "yalnız okuma"].filter(Boolean).join(", ");

  return (
    <Module id="remote" sub={summary}>
      <Row id="remote-phone" title="Telefonla bağlan" desc="Karekodu okut, anahtar yazmana gerek kalmaz.">
        <Button variant="primary" disabled={waiting} onClick={connectPhone}>{busy === "phone" ? "Hazırlanıyor" : link ? "Yeni karekod" : "Bağlan"}</Button>
      </Row>
      {link && (
        <div className="flex flex-wrap items-start gap-4 border-b border-[var(--border-subtle)] py-3">
          <QrCode text={link} />
          <div className="flex min-w-[150px] flex-1 flex-col items-start gap-2">
            <p className="set-note">Bu kod erişim anahtarını içerir, başkasına gösterme. Sayfadan çıkınca bir daha görünmez.</p>
            <CopyButton text={link} label="Bağlantıyı kopyala" />
          </div>
        </div>
      )}
      {link && !fullUse && <Notice tone="warn">Şu an telefondan yalnız okunur. Mesaj yazmak için aşağıdan tam kullanımı aç.</Notice>}
      {remote?.enabled && (
        <Row title="Erişim açık" desc={address || "Adres yok. İnternet adresi ya da yerel ağ açılınca bağlanılabilir."}>
          {address && <CopyButton text={address} label="Adresi kopyala" />}
          <Button variant="danger" disabled={waiting} onClick={() => run("off", () => save({ enabled: false, bind_lan: false }))}>Tümünü kapat</Button>
        </Row>
      )}
      <Row id="remote-write" title="Uzaktan tam kullanım" desc={fullUse ? "Mesaj yazılabilir, araçlar çalışır." : "Uzaktan yalnız okunur."}>
        <Switch label="Uzaktan tam kullanım" checked={fullUse} disabled={waiting} onChange={toggleTools} />
      </Row>
      <Row id="remote-tunnel" title="İnternetten erişim" desc={tunnel || (busy === "tunnel" || busy === "phone" ? "Açılıyor. İlk seferde Cloudflare programı iner (55 MB)." : "Cloudflare üzerinden geçici bir adres açar.")}>
        <Switch label="İnternetten erişim" checked={Boolean(tunnel)} disabled={waiting} onChange={toggleTunnel} />
      </Row>
      <Row id="remote-lan" title="Yerel ağdan erişim" desc={remote?.restart_required ? "Minus yeniden açılınca geçerli olur." : remote?.bind_lan ? "Aynı ağdaki cihazlar bağlanabilir." : "Aynı Wi-Fi'daki cihazlar bağlanamaz."}>
        <Switch label="Yerel ağdan erişim" checked={remote?.bind_lan} disabled={waiting} onChange={toggleLan} />
      </Row>
      <Row id="remote-key" title="Erişim anahtarları" desc={newKey ? "Yeni anahtar yalnız şimdi görünür, bir yere kaydet." : remote?.keys?.length ? "Her cihazın anahtarı ayrı iptal edilebilir." : "Henüz anahtar yok."}>
        {newKey && (
          <>
            <input readOnly value={newKey} aria-label="Yeni anahtar" className="ui-input set-input w-56 font-mono" />
            <CopyButton text={newKey} label="Anahtarı kopyala" />
          </>
        )}
        <Button disabled={waiting} onClick={() => run("keys", () => save({ generate_key: true, key_name: "Program" }))}>Program için anahtar</Button>
      </Row>
      {(remote?.keys || []).map((key) => (
        <div key={key.id} className="set-item py-1.5">
          <span className="min-w-0 flex-1 truncate">{keyLabel(key)}</span>
          <PanelButton icon={Trash2} label={`${keyLabel(key)} anahtarını iptal et`} danger disabled={waiting} onClick={() => revoke(key)} />
        </div>
      ))}
    </Module>
  );
}
