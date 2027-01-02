import React, { useEffect, useMemo, useState } from "react";
import { Copy, KeyRound, Smartphone, Trash2 } from "lucide-react";
import qrcode from "qrcode-generator";
import { apiOk } from "../../../api.js";
import { copyText } from "../../../utils/files/clipboard.js";
import { confirmAction } from "../../../utils/app/confirmDialog.js";
import { connectLink, keyLabel, reachableAddress } from "../../../utils/features/remoteAccess.js";
import { Button } from "../../common/ui.jsx";
import { SettingRow, ToggleSwitch } from "../common/SettingControls.jsx";
import { IconButton, Nothing, PageActions, Row, Section } from "../common/StudioPrimitives.jsx";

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
export default function RemotePage({ toast, tick }) {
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
  }, [tick, toast]);

  const copy = async (text) => (await copyText(text)) && toast?.("Kopyalandı.");

  const save = async (patch) => {
    const config = await apiOk("/api/remote/config", { method: "POST", body: JSON.stringify(patch) });
    setRemote(config);
    if (config.new_api_key) setNewKey(config.new_api_key);
    if (!config.enabled) setTunnel(null);
    if (patch.enabled === false) setNewKey("");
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
          title: "Yerel ağa aç",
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
          title: "Uzaktan tam kullanım",
          description: "Anahtarı olan cihaz mesaj yazabilir; model de bu bilgisayarda dosya değiştirip komut çalıştırabilir. Anahtarı yalnızca kendi cihazlarında kullan.",
          confirmText: "İzin ver",
        });
        if (!ok) return;
      }
      await save({ disable_tools_remote: !remote.disable_tools_remote });
    });

  const revoke = (key) =>
    run("keys", async () => {
      const ok = await confirmAction({ title: "Anahtarı iptal et", description: `${keyLabel(key)} bir daha bağlanamaz.`, confirmText: "İptal et", tone: "danger" });
      if (!ok) return;
      await save({ revoke_key: key.id });
      setNewKey("");
    });

  const address = reachableAddress(remote, tunnel);
  const link = address && newKey ? connectLink(address, newKey) : "";
  const waiting = Boolean(busy) || !remote;

  const fullUse = remote?.disable_tools_remote === false;
  const toggleTunnel = () => run("tunnel", tunnel ? async () => { await apiOk("/api/remote/tunnel/stop", { method: "POST", body: "{}" }); setTunnel(null); } : openTunnel);
  const tunnelText = busy === "tunnel" ? "Hazırlanıyor. İlk seferde Cloudflare programı iner (55 MB)." : tunnel || (remote?.enabled ? "Evden uzaktayken de bağlanmak için aç." : "Önce telefonunu bağla.");
  return (
    <>
      <PageActions>
        {remote?.enabled && <Button size="md" variant="danger" disabled={waiting} onClick={() => run("off", () => save({ enabled: false, bind_lan: false }))}>Tümünü kapat</Button>}
      </PageActions>
      <div className="st-qr">
        <div>{link ? <QrCode text={link} /> : <Smartphone aria-hidden="true" strokeWidth={1.2} />}</div>
        <div>
          <h3>{link ? "Kodu telefonunla okut" : remote?.enabled ? "Uzaktan erişim açık" : "Telefonunu bağla"}</h3>
          <p>{link ? "Kod erişim anahtarını içerir; başkasına gösterme. Bu sayfadan çıkınca bir daha görünmez." : "Düğmeye bas, çıkan karekodu telefonunun kamerasıyla okut. Anahtar yazman gerekmez."}</p>
          {link && !fullUse && <p>Telefondan şimdilik yalnız okuyabilirsin. Mesaj yazmak için aşağıdaki tam kullanımı aç.</p>}
          {!link && remote?.enabled && address && <p className="font-mono text-[12.5px] break-all">{address}</p>}
          <div className="st-acts">
            <Button size="md" variant="primary" disabled={waiting} onClick={connectPhone}>{busy === "phone" ? "Hazırlanıyor…" : link ? "Yeni kod oluştur" : "Karekod oluştur"}</Button>
            {link && <Button size="md" variant="secondary" onClick={() => copy(link)}><Copy className="w-4 h-4" /> Bağlantıyı kopyala</Button>}
          </div>
        </div>
      </div>
      <Section title="İzinler">
        <div className="st-list">
          <SettingRow title="Uzaktan tam kullanım" desc={fullUse ? "Bağlanan cihaz mesaj yazabilir, asistan araçlarını kullanabilir." : "Bağlanan cihaz yalnız okuyabilir."}><ToggleSwitch label="Uzaktan tam kullanım" checked={fullUse} disabled={waiting} onChange={toggleTools} /></SettingRow>
          <SettingRow title="Aynı Wi-Fi'dan bağlan" desc={remote?.restart_required ? "Minus'u yeniden açınca geçerli olur." : "Evindeki cihazlar doğrudan bu bilgisayara bağlanır."}><ToggleSwitch label="Aynı Wi-Fi'dan bağlan" checked={remote?.bind_lan} disabled={waiting} onChange={toggleLan} /></SettingRow>
          <SettingRow title="İnternetten bağlan (Cloudflare tüneli)" desc={tunnelText}><ToggleSwitch label="İnternetten bağlan" checked={Boolean(tunnel)} disabled={waiting || (!tunnel && !remote?.enabled)} onChange={toggleTunnel} /></SettingRow>
        </div>
      </Section>
      <Section title="Erişim anahtarları" desc="Her cihazın ve programın kendi anahtarı olur; birini iptal edince ötekiler çalışmaya devam eder." right={<Button size="md" variant="secondary" disabled={waiting} onClick={() => run("keys", () => save({ generate_key: true, key_name: "Program" }))}><KeyRound className="w-4 h-4" /> Program için anahtar</Button>}>
        {newKey && (
          <div className="st-note flex items-center gap-3 mb-3">
            <div className="min-w-0 flex-1"><p>Yeni anahtar. Şimdi kopyala, sonra bir daha görünmez.</p><code className="block mt-1 font-mono text-[13px] text-[var(--text-primary)] break-all">{newKey}</code></div>
            <IconButton icon={Copy} label="Anahtarı kopyala" onClick={() => copy(newKey)} />
          </div>
        )}
        {remote && !remote.keys?.length && <Nothing>Kayıtlı anahtar yok.</Nothing>}
        <div className="st-list">
          {(remote?.keys || []).map((key) => <Row key={key.id} title={keyLabel(key)} right={<IconButton danger icon={Trash2} label={`${keyLabel(key)} anahtarını iptal et`} disabled={waiting} onClick={() => revoke(key)} />} />)}
        </div>
      </Section>
    </>
  );
}
