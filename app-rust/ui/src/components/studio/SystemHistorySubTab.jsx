import React, { useState } from "react";
import { Undo2 } from "lucide-react";
import { Button } from "../ui.jsx";
import BackupsSubTab from "./BackupsSubTab.jsx";
import { Empty, Facts, Many, Module, Notice, Output, Row } from "../settings/kit.jsx";

export default function SystemHistorySubTab({ page, fileHist, snapshotCount, said, backupsTaken, cacheStats, scanRetention, loadFileHist, runAutoClean, backupAll, loadCacheStats, clearToolCache, undoFile, runQuickAction, quickOut, isBusy }) {
  const [ran, setRan] = useState("");
  const quick = (kind) => {
    setRan(kind);
    runQuickAction(kind);
  };
  const told = (at) => said[at] && <Notice>{said[at]}</Notice>;
  const result = (kind) => ran === kind && !isBusy(`qa_${kind}`) && quickOut && <Output text={quickOut} className="my-3" />;
  if (page === "maintenance") return (
    <>
      <Module id="backups" sub="Hafıza, sohbetler, beceriler, notlar ve ayarlar">
        <div data-setting="backup">
          <BackupsSubTab backupAll={backupAll} message={said.backups} refreshKey={backupsTaken} />
        </div>
      </Module>
      <Module id="care" sub="Sağlık kontrolü ve temizlik">
        <Row id="health" title="Sağlık kontrolü" desc="Motorların, veritabanlarının ve ayar dosyalarının yerinde olup olmadığına bakar.">
          <Button disabled={isBusy("qa_health")} onClick={() => quick("health")}>{isBusy("qa_health") ? "Bakılıyor" : "Kontrol et"}</Button>
        </Row>
        {result("health")}
        <Row id="clean" title="Geçici dosyalar" desc="Geçici dosyaları ve tarayıcı önbelleğini siler, kayıtları arşivler.">
          <Button onClick={runAutoClean}>Temizle</Button>
        </Row>
        <Row id="clean-images" title="Sohbetlerdeki eski görseller" desc="Artık kullanılmayan görsel dosyalarını siler.">
          <Button disabled={isBusy("qa_clean-images")} onClick={() => quick("clean-images")}>Temizle</Button>
        </Row>
        {result("clean-images")}
        <Row id="rotate-logs" title="Kayıt dosyaları" desc="Büyüyen kayıtları arşive ayırır.">
          <Button disabled={isBusy("qa_rotate")} onClick={() => quick("rotate")}>Arşivle</Button>
        </Row>
        {result("rotate")}
        <Row id="retention" title="15 günden eski sohbetler" desc="Yalnızca sayar, hiçbirini silmez.">
          <Button onClick={scanRetention}>Tara</Button>
        </Row>
        {told("care")}
      </Module>
    </>
  );
  return (
    <>
      <Module id="cache" sub={`${cacheStats?.entries ?? 0} kayıt, %${cacheStats?.hit_rate_pct ?? 0} kullanıldı`} actions={<><Button variant="ghost" onClick={loadCacheStats}>Yenile</Button><Button variant="danger" onClick={clearToolCache}>Boşalt</Button></>}>
        <div data-setting="tool-cache" className="py-3">
          <Facts items={[["Kayıt", cacheStats?.entries ?? 0], ["Kullanılma", `%${cacheStats?.hit_rate_pct ?? 0}`], ["Aynısı bulundu", cacheStats?.hits ?? 0], ["Benzeri bulundu", cacheStats?.semantic_hits ?? 0], ["Bulunamadı", cacheStats?.misses ?? 0]]} />
        </div>
        <p className="set-note">Aynı araç yeniden çağrılınca sonucu buradan gelir.</p>
        {told("cache")}
      </Module>
      <Module id="history" sub={fileHist.length ? `${fileHist.length} dosya, ${snapshotCount} sürüm` : "Asistanın değiştirdiği dosyalar"} actions={<Button variant="ghost" onClick={loadFileHist}>Yenile</Button>}>
        <div data-setting="file-history">
          {fileHist.length === 0 && <Empty title="Henüz değişen dosya yok" desc="Asistan bir dosyayı değiştirince önceki hâli burada saklanır." />}
          <Many items={fileHist} noun="dosya" text={(it) => it.path} render={(it) => (
            <Row key={it.path} title={<span className="break-all font-mono text-[12px]">{it.path}</span>} desc={`${it.count} sürüm`}>
              <Button onClick={() => undoFile(it.path)}><Undo2 className="w-3.5 h-3.5" /> Geri al</Button>
            </Row>
          )} />
          {told("history")}
        </div>
      </Module>
    </>
  );
}
