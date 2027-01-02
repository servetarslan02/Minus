import React, { useState } from "react";
import { Copy } from "lucide-react";
import { api } from "../../../api.js";
import { copyText } from "../../../utils/files/clipboard.js";
import { Button } from "../../common/ui.jsx";
import PathInput from "../common/PathInput.jsx";
import { Field, IconButton, Tabs } from "../common/StudioPrimitives.jsx";

const QUICK_CMDS = [
  {
    label: "En çok bellek kullananlar",
    cmd: "Get-Process | Sort-Object WorkingSet64 -Descending | Select-Object -First 8 Name, @{N='MB';E={[math]::Round($_.WorkingSet64/1MB,1)}}",
  },
  {
    label: "Minus portları",
    cmd: "Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue | Where-Object { $_.LocalPort -in 18080,18081,18082,18083,18084,18090,18500,47831 } | Select-Object LocalPort, OwningProcess",
  },
  {
    label: "Disklerde kalan yer",
    cmd: "Get-PSDrive -PSProvider FileSystem | Select-Object Name, @{N='UsedGB';E={[math]::Round($_.Used/1GB,1)}}, @{N='FreeGB';E={[math]::Round($_.Free/1GB,1)}}",
  },
];
const GIT = [["status", "Durum"], ["diff", "Değişiklikler"], ["log", "Geçmiş"], ["branch", "Dallar"]];

function Output({ text, empty, toast }) {
  return (
    <div className="relative flex-1 min-h-[220px] flex">
      <pre className="st-code flex-1 min-w-0 pr-12">{text || <span className="text-[var(--text-muted)]">{empty}</span>}</pre>
      {text && <IconButton icon={Copy} label="Çıktıyı kopyala" className="!absolute top-2 right-2" onClick={async () => (await copyText(text)) && toast?.("Çıktı kopyalandı.")} />}
    </div>
  );
}

function Shell({ psCmd, setPsCmd, psOut, runPs, isBusy, toast }) {
  const ready = !isBusy("ps") && Boolean(psCmd?.trim());
  return (
    <>
      <div className="flex gap-2">
        <input className="ui-input flex-1 min-w-0 font-mono !h-[42px]" value={psCmd} onChange={(e) => setPsCmd(e.target.value)} onKeyDown={(e) => e.key === "Enter" && ready && runPs()} placeholder="Get-Process" aria-label="PowerShell komutu" spellCheck={false} />
        <Button size="md" variant="primary" className="!h-[42px]" disabled={!ready} onClick={runPs}>{isBusy("ps") ? "Çalışıyor…" : "Çalıştır"}</Button>
      </div>
      <div className="flex flex-wrap items-center gap-2 text-[13px] text-[var(--text-secondary)]">
        Hazır komutlar:
        {QUICK_CMDS.map((c) => <Button key={c.label} size="sm" variant="secondary" onClick={() => setPsCmd(c.cmd)}>{c.label}</Button>)}
      </div>
      <Output text={psOut} empty="Komutun çıktısı burada görünür." toast={toast} />
    </>
  );
}

function Git({ toast }) {
  const [gitPath, setGitPath] = useState("");
  const [gitOut, setGitOut] = useState("");
  const [busy, setBusy] = useState({});
  const runGit = async (op) => {
    setBusy((b) => ({ ...b, git: true }));
    try {
      const body = { op };
      if (gitPath.trim()) body.path = gitPath.trim();
      const r = await api("/api/project/git", {
        method: "POST",
        body: JSON.stringify(body),
      });
      if (r.ok) {
        const out = (r.stdout || r.output || "").trim();
        setGitOut(out || "Değişiklik yok.");
      } else {
        setGitOut(r.stderr || r.error || JSON.stringify(r, null, 2));
      }
    } catch (e) {
      setGitOut(`Hata: ${e.message}`);
    } finally {
      setBusy((b) => ({ ...b, git: false }));
    }
  };
  return (
    <>
      <div className="flex flex-wrap items-end gap-3">
        <Field label="Proje klasörü" className="flex-1 basis-72"><PathInput mode="folder" value={gitPath} onChange={setGitPath} title="Proje klasörü" placeholder="Boşsa Minus'un klasörü" toast={toast} /></Field>
        <div className="st-acts">{GIT.map(([op, label]) => <Button key={op} size="md" variant="secondary" disabled={busy.git} onClick={() => runGit(op)}>{label}</Button>)}</div>
      </div>
      <Output text={gitOut} empty="Bakmak istediğin düğmeye bas; hiçbiri dosyalarını değiştirmez." toast={toast} />
    </>
  );
}

export default function ConsolePage({ place, toast, ...shell }) {
  const [tab, setTab] = useState(place.sub === "git" ? "git" : "shell");
  return (
    <div className="is-fill flex flex-col gap-4">
      <Tabs value={tab} onChange={setTab} label="Konsol" options={[{ value: "shell", label: "PowerShell" }, { value: "git", label: "Git durumu" }]} />
      {tab === "shell" ? <Shell {...shell} toast={toast} /> : <Git toast={toast} />}
    </div>
  );
}
