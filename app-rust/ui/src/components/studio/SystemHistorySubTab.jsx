import React, { useState } from "react";
import { Undo2 } from "lucide-react";
import { Button } from "../ui.jsx";
import { Empty, Facts, Group, Notice, Output, Row } from "../settings/kit.jsx";

export default function SystemHistorySubTab({ fileHist, snapshotCount, histMsg, cacheStats, scanRetention, loadFileHist, runAutoClean, backupAll, loadCacheStats, clearToolCache, undoFile, runQuickAction, quickOut, isBusy }) {
  const [ran, setRan] = useState("");
  const quick = (kind) => {
    setRan(kind);
    runQuickAction(kind);
  };
  const result = (kind) => ran === kind && !isBusy(`qa_${kind}`) && quickOut && <Output text={quickOut} className="my-3" />;
  return (
    <>
      {histMsg && <Notice>{histMsg}</Notice>}
      <Group title="Yedek">
        <Row id="backup" title="Tam yedek" desc="Hafıza, sohbetler, beceriler, notlar ve ayarlar.">
          <Button variant="primary" onClick={backupAll}>Yedek al</Button>
        </Row>
      </Group>
      <Group title="Bakım">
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
      </Group>
      <Group title="Araç önbelleği" note="Aynı araç yeniden çağrılınca sonucu buradan gelir" actions={<><Button variant="ghost" onClick={loadCacheStats}>Yenile</Button><Button variant="danger" onClick={clearToolCache}>Boşalt</Button></>}>
        <div data-setting="tool-cache" className="py-3">
          <Facts items={[["Kayıt", cacheStats?.entries ?? 0], ["Kullanılma", `%${cacheStats?.hit_rate_pct ?? 0}`], ["Aynısı bulundu", cacheStats?.hits ?? 0], ["Benzeri bulundu", cacheStats?.semantic_hits ?? 0], ["Bulunamadı", cacheStats?.misses ?? 0]]} />
        </div>
      </Group>
      <Group title="Dosya geçmişi" note={fileHist.length ? `${fileHist.length} dosya, ${snapshotCount} sürüm` : ""} actions={<Button variant="ghost" onClick={loadFileHist}>Yenile</Button>}>
        <div data-setting="file-history">
          {fileHist.length === 0 && <Empty title="Henüz değişen dosya yok" desc="Asistan bir dosyayı değiştirince önceki hâli burada saklanır." />}
          {fileHist.map((it) => (
            <Row key={it.path} title={<span className="break-all font-mono text-[12px]">{it.path}</span>} desc={`${it.count} sürüm`}>
              <Button onClick={() => undoFile(it.path)}><Undo2 className="w-3.5 h-3.5" /> Geri al</Button>
            </Row>
          ))}
        </div>
      </Group>
    </>
  );
}
