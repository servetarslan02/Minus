import React, { useEffect, useEffectEvent, useMemo, useState } from "react";
import {

  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Cpu,
  Database,
  FileCode2,
  FolderOpen,
  FolderPlus,
  FolderSearch,
  Gauge,
  HardDrive,
  Layers,
  Play,
  RefreshCw,
  RotateCcw,
  Save,
  Search,
  Server,
  Sliders,
  Sparkles,
  Square,
  Terminal,
  Trash2,
  Undo2,
  X,
  Zap,
} from "lucide-react";
import { api } from "../../api.js";
import { Badge, Button, SegmentedControl, StatusDot } from "../ui.jsx";
import ModelBrandIcon from "../ModelBrandIcon.jsx";
import { EmptyState } from "./StudioPrimitives.jsx";
import CloudProvidersCard from "./CloudProvidersCard.jsx";

function fmtTaskMgrSpeed(bytesPerSec) {
  const b = Math.max(0, Number(bytesPerSec) || 0);
  if (b < 1024) return "0 KB/sn";
  const kb = b / 1024;
  if (kb < 1024) return `${Math.round(kb)} KB/sn`;
  const mb = kb / 1024;
  if (mb < 1024) return `${mb >= 100 ? mb.toFixed(0) : mb.toFixed(1)} MB/sn`;
  return `${(mb / 1024).toFixed(2)} GB/sn`;
}

const CTX_PRESETS = [
  { label: "8K", val: "8192" },
  { label: "32K", val: "32768" },
  { label: "64K", val: "65536" },
  { label: "128K", val: "131072" },
  { label: "256K", val: "262144" },
  { label: "512K", val: "524288" },
  { label: "1M", val: "1048576" },
];

const MAX_TOK_PRESETS = ["2048", "4096", "8192", "12288", "16384", "32768"];

const RESOURCE_PROFILES = [
  { value: "work", label: "Dengeli (work)" },
  { value: "performance", label: "Performans" },
];

const QWEN4_EFFORT_OPTIONS = [
  { value: "off", label: "Off" },
  { value: "low", label: "Low" },
  { value: "medium", label: "Medium" },
  { value: "high", label: "High" },
  { value: "xhigh", label: "X-High" },
];

const GLIMMER_EFFORT_OPTIONS = [
  { value: "off", label: "Off" },
  { value: "low", label: "Low" },
  { value: "medium", label: "Medium" },
  { value: "high", label: "High" },
  { value: "xhigh", label: "X-High" },
];

const REASONING_BUDGET_PRESETS = [
  { val: "0", label: "Sınırsız" },
  { val: "1024", label: "1K" },
  { val: "4096", label: "4K" },
  { val: "8192", label: "8K" },
  { val: "16384", label: "16K" },
  { val: "32768", label: "32K" },
];

const EFFORT_POS_OPTIONS = [
  { value: "start", label: "Başta (start)" },
  { value: "end", label: "Sonda (end · KV dostu)" },
];

const ANTHROPIC_THINK_OPTIONS = [
  { value: "model", label: "Model Varsayılanı" },
  { value: "on_request", label: "Yalnızca İstekle" },
];

const QWEN4_KV_TYPES = ["int8", "fp8", "k8v4", "q4_0", "fp16"];
const GLIMMER_KV_TYPES = ["auto", "fp16", "q8_0", "q5_0", "q4_1", "nvfp4", "q4_0"];

const KV_HINTS = {
  int8: "Varsayılan · en yüksek kaliteyle aynı, hızlı okuma (~10.5 KB/parça)",
  fp8: "NVIDIA ekran kartları için · dengeli bellek (~10.5 KB/parça)",
  k8v4: "Hibrit · uzun sohbetlerde daha az ekran kartı belleği (~8.2 KB/parça)",
  q4_0: "En düşük bellek · çok uzun sohbetler için ideal (~5.8 KB/parça)",
  fp16: "Tam 16-bit hassasiyet · en yüksek bellek kullanımı (~20.5 KB/parça)",
  auto: "Motor donanıma göre en uygun formatı otomatik seçer",
  q8_0: "8-bit yüksek hassasiyetli konuşma hafızası",
  q5_0: "5-bit dengeli konuşma hafızası",
  q4_1: "4-bit yüksek doğruluklu konuşma hafızası",
  nvfp4: "Yeni nesil NVIDIA ekran kartları için hızlandırılmış hafıza",
};

const KV_RESIDENT_PRESETS = [
  { val: "0", label: "Kapalı" },
  { val: "20480", label: "20K" },
  { val: "32768", label: "32K" },
  { val: "49152", label: "48K" },
  { val: "65536", label: "64K" },
];

const MTP_MODE_OPTIONS = [
  { value: "auto", label: "Otomatik" },
  { value: "on", label: "Açık" },
  { value: "off", label: "Kapalı" },
];

const DRAFTING_OPTIONS = [
  { value: "auto", label: "auto" },
  { value: "mtp", label: "mtp" },
  { value: "dflash2", label: "dflash2" },
  { value: "off", label: "off" },
];

const PREFILL_PRESETS = ["auto", "2048", "4096", "6144", "8192", "auto:16384", "auto:32768"];
const SPEC_PRESETS = [
  { val: "0", label: "Kapalı" },
  { val: "1", label: "1" },
  { val: "2", label: "2" },
  { val: "3", label: "3" },
  { val: "4", label: "4" },
];
const SPEC_MIN_P_PRESETS = ["0.3", "0.45", "0.5", "0.6", "0.7"];
const EXPERT_CACHE_PRESETS = ["auto", "0", "1024", "2048", "4096", "8192"];
const VRAM_RESERVE_PRESETS = ["0", "256", "512", "700", "1024", "2048"];
const RAM_KEEP_PRESETS = ["0", "1", "2", "4", "5", "8"];
const IO_GUARD_PRESETS = ["200", "400", "600", "800", "1000"];
const VISION_TOK_PRESETS = ["256", "512", "1024", "2048", "4096"];
const VISION_MIN_TOK_PRESETS = ["0", "64", "128", "256"];
const PARALLEL_PRESETS = ["1", "2", "4", "8"];
const IDLE_UNLOAD_PRESETS = [
  { val: "0", label: "Asla" },
  { val: "300", label: "5 dk" },
  { val: "900", label: "15 dk" },
  { val: "1800", label: "30 dk" },
  { val: "3600", label: "1 sa" },
];
const SILENCE_PRESETS = [
  { val: "0", label: "Bekle" },
  { val: "60", label: "60s" },
  { val: "180", label: "180s" },
  { val: "300", label: "300s" },
  { val: "600", label: "600s" },
];
const PENALTY_LAST_N_PRESETS = ["64", "128", "256", "512"];

const SAMPLING_PRESETS = [
  { label: "Hassas · Kod", temp: "0.2", topP: "0.85", topK: "40", minP: "0.05", repPen: "1.0", presPen: "0.0", freqPen: "0.0", penaltyLastN: "64" },
  { label: "Dengeli", temp: "0.7", topP: "0.95", topK: "64", minP: "0.0", repPen: "1.0", presPen: "0.0", freqPen: "0.0", penaltyLastN: "64" },
  { label: "Yaratıcı", temp: "1.0", topP: "0.98", topK: "64", minP: "0.0", repPen: "1.05", presPen: "0.0", freqPen: "0.0", penaltyLastN: "64" },
];

function fmtCtxShort(n) {
  const num = Number(n || 0);
  if (!num) return "—";
  if (num >= 1048576) return `${Math.round(num / 1048576)}M`;
  if (num >= 1024) return `${Math.round(num / 1024)}K`;
  return String(num);
}

function SettingRow({ title, desc, children }) {
  return (
    <div className="py-3.5 px-5 flex flex-col sm:flex-row sm:items-center justify-between gap-3">
      <div className="min-w-0 max-w-md">
        <div className="text-[13.5px] font-medium text-[var(--text-primary)]">{title}</div>
        {desc && <div className="text-[12px] text-[var(--text-muted)] mt-0.5 leading-snug">{desc}</div>}
      </div>
      <div className="shrink-0 flex items-center gap-2 flex-wrap">{children}</div>
    </div>
  );
}

function PillGroup({ value, onChange, options, mono = false }) {
  return (
    <div className="inline-flex flex-wrap items-center p-0.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border)]">
      {options.map((opt) => {
        const val = typeof opt === "string" ? opt : opt.value ?? opt.val;
        const lbl = typeof opt === "string" ? opt : opt.label;
        const active = String(value ?? "") === String(val);
        return (
          <button
            key={String(val)}
            type="button"
            onClick={() => onChange(val)}
            className={`h-7 px-2.5 rounded-[9px] text-[12px] transition cursor-pointer ${
              mono ? "font-mono" : "font-medium"
            } ${
              active
                ? "bg-[var(--accent-soft)] text-[var(--accent-text)] shadow-xs"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            }`}
          >
            {lbl}
          </button>
        );
      })}
    </div>
  );
}

function ToggleSwitch({ checked, onChange, disabled = false, labelOn = "Açık", labelOff = "Kapalı" }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={Boolean(checked)}
      disabled={disabled}
      onClick={() => {
        if (!disabled) onChange(!checked);
      }}
      className="inline-flex items-center gap-2.5 cursor-pointer group disabled:opacity-50 disabled:cursor-not-allowed"
    >
      <span className="text-[12px] font-medium text-[var(--text-secondary)] group-hover:text-[var(--text-primary)]">
        {checked ? labelOn : labelOff}
      </span>
      <span
        className={`relative inline-flex h-6 w-11 items-center rounded-full border transition-colors ${
          checked
            ? "bg-[var(--accent)] border-[var(--accent-border)]"
            : "bg-[var(--bg-canvas)] border-[var(--border)]"
        }`}
      >
        <span
          className={`inline-block h-4 w-4 rounded-full bg-white shadow-sm transition-transform ${
            checked ? "translate-x-5" : "translate-x-1"
          }`}
        />
      </span>
    </button>
  );
}

const ROLE_META = {
  model: { label: "Ana Model", tone: "accent" },
  shard1: { label: "Shard 1 (Model)", tone: "accent" },
  shard2: { label: "Shard 2 / PLE", tone: "info" },
  ple: { label: "PLE Katmanı", tone: "info" },
  mmproj: { label: "Görsel (mmproj)", tone: "success" },
  vision: { label: "Görsel (Vision)", tone: "success" },
  mtp: { label: "MTP Taslak", tone: "warning" },
  loop: { label: "Loop Adaptör", tone: "warning" },
  other: { label: "Diğer", tone: "neutral" },
};

const STRATA_FAMILIES = [
  { val: "", label: "Otomatik" },
  { val: "qwen4-35b-a3b", label: "Qwen4-35B-A3B" },
  { val: "glimmer", label: "Glimmer 1.5 30B" },
  { val: "qwen", label: "Qwen3.8-Flash-Next" },
  { val: "swift", label: "Swift 1.5" },
  { val: "nemochonk", label: "Nemochonk 95B" },
  { val: "ling-3.2-air", label: "Ling-3.2-Air" },
  { val: "inkling-2-mini", label: "Inkling-2-Mini" },
  { val: "hy4-flash", label: "HY4-Flash" },
];

const VISION_ADOPT_OPTS = [
  { val: "", label: "Otomatik" },
  { val: "yes", label: "Açık (Önerilen)" },
  { val: "cpu", label: "CPU" },
  { val: "gpu", label: "GPU" },
  { val: "no", label: "Kapalı" },
];

function fmtBytesGb(bytes) {
  const n = Number(bytes || 0);
  if (!n) return "—";
  if (n >= 1024 ** 3) return `${(n / 1024 ** 3).toFixed(2)} GB`;
  if (n >= 1024 ** 2) return `${(n / 1024 ** 2).toFixed(0)} MB`;
  return `${Math.round(n / 1024)} KB`;
}

export default function ModelsTab({
  status,
  modelsData,
  selectedModel,
  modelForm,
  setModelForm,
  selectModelForEdit,
  saveModelConfig,
  svcAction,
  isBusy,
  toast,
  onRefreshStatus,
  onReloadModels,
}) {
  const [engineTab, setEngineTab] = useState("strata");
  const [settingsTab, setSettingsTab] = useState("general");
  const [importOpen, setImportOpen] = useState(false);
  const [importPath, setImportPath] = useState("");
  const [scanBusy, setScanBusy] = useState(false);
  const [adoptBusy, setAdoptBusy] = useState(false);
  const [scanResult, setScanResult] = useState(null);
  const [scanError, setScanError] = useState("");
  const [showManualRoles, setShowManualRoles] = useState(false);
  const [rollbackBusy, setRollbackBusy] = useState(false);
  const [rollbackConfirm, setRollbackConfirm] = useState(false);
  const [updateCheckBusy, setUpdateCheckBusy] = useState(false);
  const [editFilesOpen, setEditFilesOpen] = useState(false);
  const [filesBusy, setFilesBusy] = useState(false);
  const [deleteProfileBusy, setDeleteProfileBusy] = useState(false);
  const [deleteProfileConfirm, setDeleteProfileConfirm] = useState(false);
  const [pickingKey, setPickingKey] = useState("");
  const [modelSearch, setModelSearch] = useState("");
  const [modelsCollapsed, setModelsCollapsed] = useState(false);
  const [ioGuard, setIoGuard] = useState(null);
  const [ioGuardInput, setIoGuardInput] = useState("800");
  const [ioGuardBusy, setIoGuardBusy] = useState(false);

  const refreshIoGuard = async (syncInput = false) => {
    try {
      const res = await api("/api/strata/io-guard");
      if (res?.ok) {
        setIoGuard(res);
        if (syncInput && res.config?.max_mb_s != null) {
          setIoGuardInput(String(res.config.max_mb_s));
        }
      }
    } catch {
      // sessiz geç
    }
  };

  const updateIoGuard = async (patch) => {
    setIoGuardBusy(true);
    try {
      const res = await api("/api/strata/io-guard", {
        method: "POST",
        body: JSON.stringify(patch),
      });
      if (res?.ok) {
        setIoGuard(res);
        if (res.config?.max_mb_s != null) {
          setIoGuardInput(String(res.config.max_mb_s));
        }
        if (Object.prototype.hasOwnProperty.call(patch, "enabled")) {
          toast?.(patch.enabled ? `SSD koruması açıldı (${res.config?.max_mb_s || 800} MB/s).` : "SSD koruması kapatıldı.");
        }
      } else {
        toast?.(res?.error || "SSD koruma ayarı kaydedilemedi.", "err");
      }
    } catch (e) {
      toast?.(e?.message || "SSD koruma hatası.", "err");
    } finally {
      setIoGuardBusy(false);
    }
  };

  const refreshStatusNow = useEffectEvent(() => onRefreshStatus?.());
  useEffect(() => {
    refreshIoGuard(true);
    refreshStatusNow();
    const ioId = setInterval(() => {
      if (!document.hidden) refreshIoGuard(false);
    }, 500);
    const stId = setInterval(() => {
      if (!document.hidden) refreshStatusNow();
    }, 1000);
    return () => {
      clearInterval(ioId);
      clearInterval(stId);
    };
  }, []);
  const [filePathsForm, setFilePathsForm] = useState({
    shard1: "",
    shard2: "",
    mmproj: "",
    mtp: "",
    loop: "",
  });
  const [adoptForm, setAdoptForm] = useState({
    family: "",
    model: "",
    custom_label: "",
    vision: "",
    shard1: "",
    shard2: "",
    mmproj: "",
    mtp: "",
  });

  const pickPath = async (mode, title, initialDir, onPicked, keyName) => {
    setPickingKey(keyName || mode);
    try {
      const res = await api("/api/dialog/pick", {
        method: "POST",
        body: JSON.stringify({
          mode,
          title,
          initial_dir: initialDir || "",
        }),
      });
      if (!res?.ok) {
        toast?.(res?.error || "Seçici pencere açılamadı.", "err");
        return;
      }
      if (!res.cancelled && res.path) {
        onPicked?.(res.path);
      }
    } catch (e) {
      toast?.(e?.message || "Seçici pencere hatası.", "err");
    } finally {
      setPickingKey("");
    }
  };

  const runCheckStrataUpdates = async () => {
    if (updateCheckBusy) return;
    setUpdateCheckBusy(true);
    try {
      const res = await api("/api/strata/updates");
      if (res?.ok && res?.has_update) {
        window.dispatchEvent(new CustomEvent("minus:strata-update-found", { detail: res }));
        toast?.(res.summary || "Yeni Strata güncellemesi mevcut.");
      } else if (res?.ok) {
        toast?.("Strata bileşenleri güncel.");
      } else {
        toast?.(res?.error || "Güncelleme kontrolü başarısız.", "err");
      }
    } catch (e) {
      toast?.(e?.message || "Güncelleme kontrol hatası.", "err");
    } finally {
      setUpdateCheckBusy(false);
    }
  };

  const runRollbackStrata = async () => {
    setRollbackConfirm(false);
    setRollbackBusy(true);
    try {
      const res = await api("/api/strata/update", {
        method: "POST",
        timeoutMs: 210000,
        body: JSON.stringify({ action: "rollback" }),
      });
      if (res?.ok) {
        toast?.("Önceki Strata motor sürümüne dönüldü.");
        onRefreshStatus?.();
        runCheckStrataUpdates();
      } else {
        toast?.(res?.error || "Rollback başarısız oldu.", "err");
      }
    } catch (e) {
      toast?.(e?.message || "Rollback hatası.", "err");
    } finally {
      setRollbackBusy(false);
    }
  };

  const openEditFiles = (cfgObj) => {
    const f = cfgObj?.files || {};
    setFilePathsForm({
      shard1: f.model || f.shard1 || cfgObj?.native_path || "",
      shard2: f.ple || f.shard2 || "",
      mmproj: f.mmproj || f.vision || "",
      mtp: f.mtp || "",
      loop: f.loop || "",
    });
    setDeleteProfileConfirm(false);
    setEditFilesOpen((v) => !v);
  };

  const saveProfileFilePaths = async (modelObj, cfgObj) => {
    if (!cfgObj?.config_path || !modelObj?.id) return;
    setFilesBusy(true);
    try {
      const res = await api("/api/models/configure", {
        method: "POST",
        body: JSON.stringify({
          id: modelObj.id,
          strata_config_path: cfgObj.config_path,
          file_roles: {
            shard1: filePathsForm.shard1,
            shard2: filePathsForm.shard2,
            mmproj: filePathsForm.mmproj,
            mtp: filePathsForm.mtp,
            loop: filePathsForm.loop,
          },
        }),
      });
      if (!res?.ok) {
        toast?.(res?.error || "Dosya yolları güncellenemedi.", "err");
        return;
      }
      toast?.("Profil dosya yolları kaydedildi.");
      setEditFilesOpen(false);
      await onReloadModels?.();
      onRefreshStatus?.();
    } catch (e) {
      toast?.(e?.message || "Dosya yolu kayıt hatası.", "err");
    } finally {
      setFilesBusy(false);
    }
  };

  const deleteCurrentProfile = async (cfgObj) => {
    if (!cfgObj?.config_path) return;
    const label = cfgObj.shape_title || cfgObj.model_name || cfgObj.config_id || "profil";
    setDeleteProfileConfirm(false);
    setDeleteProfileBusy(true);
    try {
      const res = await api("/api/strata/profile/delete", {
        method: "POST",
        body: JSON.stringify({ config_path: cfgObj.config_path }),
      });
      if (!res?.ok) {
        toast?.(res?.error || "Profil silinemedi.", "err");
        return;
      }
      toast?.(`"${label}" profili silindi.`);
      setEditFilesOpen(false);
      await onReloadModels?.();
      onRefreshStatus?.();
    } catch (e) {
      toast?.(e?.message || "Profil silme hatası.", "err");
    } finally {
      setDeleteProfileBusy(false);
    }
  };

  const runScanPath = async (pathOverride) => {
    const target = String(pathOverride ?? importPath).trim();
    if (!target) {
      toast?.("Taranacak klasör veya model dosyası yolunu girin.", "err");
      return;
    }
    setImportPath(target);
    setImportOpen(true);
    setScanBusy(true);
    setScanError("");
    try {
      const res = await api("/api/strata/scan", {
        method: "POST",
        body: JSON.stringify({ path: target }),
      });
      if (!res?.ok) {
        setScanResult(null);
        setScanError(res?.error || "Tarama başarısız oldu.");
        return;
      }
      const scData = res.scan || {};
      setScanResult(scData);
      const firstBuild = Array.isArray(scData.builds) && scData.builds.length > 0 ? scData.builds[0] : null;
      const files = Array.isArray(scData.files) ? scData.files : [];
      const pickRole = (roles) => files.find((f) => roles.includes(String(f.role || "").toLowerCase()))?.path || "";
      setAdoptForm((prev) => ({
        ...prev,
        family: firstBuild?.family || prev.family || "",
        model: firstBuild?.model || prev.model || "",
        shard1: pickRole(["shard1", "model"]),
        shard2: pickRole(["shard2", "ple"]),
        mmproj: pickRole(["mmproj", "vision"]),
        mtp: pickRole(["mtp"]),
      }));
    } catch (e) {
      setScanResult(null);
      setScanError(e?.message || "Tarama hatası.");
    } finally {
      setScanBusy(false);
    }
  };

  const runAdoptProfile = async () => {
    const target = importPath.trim();
    if (!target) {
      toast?.("Model klasörü veya dosya yolu gerekli.", "err");
      return;
    }
    setAdoptBusy(true);
    try {
      const payload = {
        path: target,
        port: Number(modelsData?.strata_port || 18500),
      };
      if (adoptForm.family.trim()) payload.family = adoptForm.family.trim();
      if (adoptForm.model.trim()) payload.model = adoptForm.model.trim();
      if (adoptForm.custom_label.trim()) payload.custom_label = adoptForm.custom_label.trim();
      if (adoptForm.vision.trim()) payload.vision = adoptForm.vision.trim();
      if (showManualRoles) {
        const roles = {};
        for (const k of ["shard1", "shard2", "mmproj", "mtp"]) {
          if (adoptForm[k]?.trim()) roles[k] = adoptForm[k].trim();
        }
        if (Object.keys(roles).length > 0) payload.file_roles = roles;
      }
      const res = await api("/api/strata/adopt", {
        method: "POST",
        body: JSON.stringify(payload),
      });
      if (!res?.ok) {
        toast?.(res?.error || "Strata profili oluşturulamadı.", "err");
        return;
      }
      toast?.("Strata profili oluşturuldu ve kullanıma hazır.");
      setImportOpen(false);
      await onReloadModels?.();
      onRefreshStatus?.();
    } catch (e) {
      toast?.(e?.message || "Profil oluşturma hatası.", "err");
    } finally {
      setAdoptBusy(false);
    }
  };

  const gpu = status?.hardware?.gpu;
  const cpu = status?.hardware?.cpu;
  const ram = status?.hardware?.ram;
  const disk = status?.hardware?.disk;

  const strataSvc = status?.services?.strata || {};
  const strataUp = Boolean(strataSvc.running);
  const strataStarting = Boolean(strataSvc.starting);
  const strataReady = Boolean(strataSvc.ready);
  const strataManaged = Boolean(strataSvc.managed_by_minus ?? modelsData?.strata_managed);
  const strataPort = strataSvc.port || modelsData?.strata_port || 18500;
  const strataLive = strataSvc.live || null;
  const strataLogTail = Array.isArray(strataSvc.log_tail) ? strataSvc.log_tail : [];

  const vramUsedGb = gpu ? (Number(gpu.vram_used_mb || 0) / 1024).toFixed(1) : null;
  const vramTotalGb = gpu ? (Number(gpu.vram_total_mb || 0) / 1024).toFixed(0) : null;
  const vramPct =
    gpu?.vram_total_mb > 0 ? Math.min(100, Math.round((gpu.vram_used_mb / gpu.vram_total_mb) * 100)) : 0;
  const gpuUtilPct = gpu?.util_pct !== undefined ? Math.min(100, Math.max(0, Math.round(Number(gpu.util_pct) || 0))) : 0;
  const gpuPowerW = gpu?.power_w !== undefined && Number(gpu.power_w) > 0 ? Math.round(Number(gpu.power_w)) : null;
  const cpuPct = cpu?.util_pct !== undefined ? Math.min(100, Math.max(0, Math.round(Number(cpu.util_pct) || 0))) : 0;
  const ramPct = ram?.total_gb > 0 ? Math.min(100, Math.round((ram.used_gb / ram.total_gb) * 100)) : 0;
  const diskPct = disk?.total_gb > 0 ? Math.min(100, Math.round((disk.used_gb / disk.total_gb) * 100)) : 0;

  const normCfgPath = (p) => String(p || "").trim().replace(/\\/g, "/").toLowerCase();
  const activeStrataCfgPath = normCfgPath(
    strataSvc.active_config_path || modelsData?.active_strata_config_path || ""
  );
  const activeStrataModelId = String(
    strataSvc.active_model_id || modelsData?.active_strata_model_id || ""
  )
    .trim()
    .toLowerCase();

  const activeConfiguredModelId = String(
    status?.active?.model || modelsData?.active?.model || ""
  )
    .trim()
    .toLowerCase();

  const matchesActiveModelId = (m, targetId) => {
    if (!m || !targetId) return false;
    const mn = String(m.strata_config?.model_name || "").trim().toLowerCase();
    const mid = String(m.id || "").trim().toLowerCase();
    return (
      (mn && mn === targetId) ||
      mid === targetId ||
      mid === `strata-${targetId}` ||
      (mn && `strata-${mn}` === targetId)
    );
  };

  const matchesLiveStrata = (m) => {
    if (!m) return false;
    const cfgPath = normCfgPath(m.strata_config?.config_path);
    if (activeStrataCfgPath && cfgPath && cfgPath === activeStrataCfgPath) return true;
    if (activeStrataModelId && matchesActiveModelId(m, activeStrataModelId)) return true;
    return false;
  };

  const isModelRunning = (m) => {
    if (!m || !strataUp) return false;
    if (activeStrataCfgPath || activeStrataModelId) {
      if (matchesLiveStrata(m)) return true;
    }
    if (m.active_strata) return true;
    // Fallback: Strata çalışıyor ama status.services.strata.active_* boşsa seçili/aktif model id ile eşleştir
    if (!activeStrataCfgPath && !activeStrataModelId && activeConfiguredModelId) {
      return matchesActiveModelId(m, activeConfiguredModelId);
    }
    return false;
  };

  const isModelStarting = (m) => {
    if (!m || strataUp || !strataStarting) return false;
    if (activeStrataCfgPath || activeStrataModelId) {
      if (matchesLiveStrata(m)) return true;
    }
    if (m.starting_strata) return true;
    if (!activeStrataCfgPath && !activeStrataModelId && activeConfiguredModelId) {
      return matchesActiveModelId(m, activeConfiguredModelId);
    }
    return false;
  };

  // Sabit ve deterministik sıralama: model başlatıldığında veya kaydedildiğinde kartlar yer değiştirmez.
  const strataModels = useMemo(() => {
    const all = (modelsData?.models || []).filter(
      (m) => m.provider === "strata" || m.kind === "strata"
    );
    return [...all].sort((a, b) => {
      const aScore = (a.has_strata_config ? 2 : 0) + (a.is_complete ? 1 : 0);
      const bScore = (b.has_strata_config ? 2 : 0) + (b.is_complete ? 1 : 0);
      if (bScore !== aScore) return bScore - aScore;
      const aKey = String(a.strata_config?.model_name || a.id || a.name || "");
      const bKey = String(b.strata_config?.model_name || b.id || b.name || "");
      const cmp = aKey.localeCompare(bKey, "tr");
      if (cmp !== 0) return cmp;
      return String(a.strata_config?.config_path || a.path || "").localeCompare(
        String(b.strata_config?.config_path || b.path || "")
      );
    });
  }, [modelsData]);

  const activeStrataModel =
    selectedModel && (selectedModel.provider === "strata" || selectedModel.kind === "strata")
      ? selectedModel
      : strataModels[0] || null;

  const runningStrataModel = strataModels.find((m) => isModelRunning(m) || isModelStarting(m)) || null;
  const runningModelLabel =
    runningStrataModel?.strata_config?.model_name ||
    strataSvc.active_model_id ||
    modelsData?.active_strata_model_id ||
    runningStrataModel?.strata_config?.shape_title ||
    strataSvc.active_model_name ||
    "";
  const isSelectedRunning = isModelRunning(activeStrataModel);
  const isSelectedStarting = isModelStarting(activeStrataModel);

  const sc = activeStrataModel?.strata_config || null;
  const yc = activeStrataModel?.yaml_config || null;
  const hasProfile = Boolean(activeStrataModel?.has_strata_config && sc);
  const isGlimmer = /glimmer/i.test(`${activeStrataModel?.id || ""} ${activeStrataModel?.name || ""} ${sc?.arch || ""}`);
  const isQwen4 = !isGlimmer && /qwen4/i.test(`${activeStrataModel?.id || ""} ${activeStrataModel?.name || ""} ${sc?.arch || ""}`);
  const kvOptions = isGlimmer ? GLIMMER_KV_TYPES : QWEN4_KV_TYPES;
  const effortOptions = isGlimmer ? GLIMMER_EFFORT_OPTIONS : QWEN4_EFFORT_OPTIONS;

  const compactionPct = useMemo(() => {
    const raw = Number(modelForm.compaction_threshold ?? yc?.compaction_threshold ?? 0.95);
    if (!Number.isFinite(raw) || raw <= 0) return 95;
    const pct = raw <= 1 ? Math.round(raw * 100) : Math.round(raw);
    return Math.min(98, Math.max(50, pct));
  }, [modelForm.compaction_threshold, yc?.compaction_threshold]);
  const tier1Pct = Math.max(50, compactionPct - 7);
  const untouchedPct = Math.max(0, tier1Pct - 1);
  const tier3Pct = Math.min(98, compactionPct + 3);

  useEffect(() => {
    setEditFilesOpen(false);
    setDeleteProfileConfirm(false);
    setRollbackConfirm(false);
  }, [activeStrataModel?.id, sc?.config_path]);

  const isDirty = useMemo(() => {
    if (!sc) return false;
    const normEffort = (v) => (v === "none" ? "off" : v || "high");
    const normProfile = (v) => (v === "performance" ? "performance" : "work");
    const samp = sc.sampling || {};
    const savedMaxTokens = String(
      yc?.max_tokens || activeStrataModel?.ini_config?.max_tokens || "12288"
    );
    return (
      String(modelForm["ctx-size"] || "") !== String(sc.max_context || "") ||
      String(modelForm.max_tokens || "12288") !== savedMaxTokens ||
      String(modelForm.strata_kv || "") !== String(sc.kv || "") ||
      Boolean(modelForm.strata_kv_grow) !== Boolean(sc.kv_grow) ||
      String(modelForm.strata_kv_resident || "0") !== String(sc.kv_resident || "0") ||
      Boolean(modelForm.strata_prompt_cache_spread) !== Boolean(sc.prompt_cache_spread) ||
      Boolean(modelForm.strata_vram_elastic) !== Boolean(sc.vram_elastic) ||
      String(modelForm.strata_mtp_mode || "auto") !== String(sc.mtp_mode || "auto") ||
      String(modelForm.strata_drafting || "auto") !== String(sc.drafting || "auto") ||
      Boolean(modelForm.strata_batch_mtp) !== Boolean(sc.batch_mtp) ||
      String(modelForm.strata_parallel || "1") !== String(sc.parallel || "1") ||
      String(modelForm.strata_reasoning_budget_tokens || "0") !== String(sc.reasoning_budget_tokens || "0") ||
      Boolean(modelForm.strata_fit_max_tokens) !== (sc.fit_max_tokens !== undefined ? Boolean(sc.fit_max_tokens) : true) ||
      String(modelForm.strata_effort_position || "start") !== String(sc.effort_position || "start") ||
      String(modelForm.strata_anthropic_thinking || "model") !== String(sc.anthropic_thinking || "model") ||
      String(modelForm.strata_idle_unload_s || "0") !== String(sc.idle_unload_s || "0") ||
      Boolean(modelForm.strata_lazy_load) !== Boolean(sc.lazy_load) ||
      String(modelForm.strata_engine_silence_s || "300") !== String(sc.engine_silence_s || "300") ||
      Boolean(modelForm.strata_api_monitor) !== Boolean(sc.api_monitor) ||
      String(modelForm.strata_aliases || "") !== String(sc.aliases || "") ||
      String(modelForm.strata_vision_tokens || "1024") !== String(sc.vision_tokens || "1024") ||
      String(modelForm.strata_vision_min_tokens || "0") !== String(sc.vision_min_tokens || "0") ||
      String(modelForm.strata_prefill || "") !== String(sc.prefill || "") ||
      String(modelForm.strata_spec ?? "") !== String(sc.spec ?? "") ||
      String(modelForm.strata_spec_min_p || "") !== String(sc.spec_min_p || "0.5") ||
      String(modelForm.strata_expert_cache || "") !== String(sc.expert_cache || "auto") ||
      String(modelForm.strata_vram_reserve || "") !== String(sc.vram_reserve_mib || "512") ||
      String(modelForm.strata_ram_keep_gib || "") !== String(sc.ram_keep_gib || "5") ||
      normProfile(modelForm.strata_resource_profile) !== normProfile(sc.resource_profile) ||
      Boolean(modelForm.strata_vision) !== Boolean(sc.vision) ||
      normEffort(modelForm["reasoning-effort"]) !== normEffort(sc.effort) ||
      String(modelForm.strata_min_p ?? "0") !== String(samp.min_p ?? "0") ||
      String(modelForm.strata_repetition_penalty ?? "1.0") !== String(samp.repetition_penalty ?? "1.0") ||
      String(modelForm.strata_presence_penalty ?? "0") !== String(samp.presence_penalty ?? "0") ||
      String(modelForm.strata_frequency_penalty ?? "0") !== String(samp.frequency_penalty ?? "0") ||
      String(modelForm.strata_penalty_last_n ?? "64") !== String(samp.penalty_last_n ?? "64") ||
      String(modelForm.strata_seed ?? "") !== String(samp.seed ?? "")
    );
  }, [activeStrataModel?.ini_config?.max_tokens, modelForm, sc, yc]);

  const tempVal = Math.min(2, Math.max(0, Number(modelForm.temp ?? 0.8) || 0));
  const topPVal = Math.min(1, Math.max(0.05, Number(modelForm["top-p"] ?? 0.95) || 0.95));
  const topKVal = Math.min(64, Math.max(1, Number(modelForm["top-k"] ?? 64) || 64));
  const minPVal = Math.min(1, Math.max(0, Number(modelForm.strata_min_p ?? 0) || 0));
  const repPenVal = Math.min(2, Math.max(0.8, Number(modelForm.strata_repetition_penalty ?? 1.0) || 1.0));
  const presPenVal = Math.min(2, Math.max(0, Number(modelForm.strata_presence_penalty ?? 0) || 0));
  const freqPenVal = Math.min(2, Math.max(0, Number(modelForm.strata_frequency_penalty ?? 0) || 0));

  const stateLabel = strataUp
    ? strataLive?.state === "reading"
      ? `Okuyor · ${Math.round(strataLive.prefill_tok_s || 0)} t/s`
      : strataLive?.state === "generating"
        ? `Yazıyor · ${(strataLive.tok_s || 0).toFixed(1)} t/s`
        : strataReady
          ? "Hazır"
          : "Bağlı"
    : strataStarting
      ? "Yükleniyor…"
      : "Kapalı";

  const commandPreview = useMemo(() => {
    const parts = [
      `STRATA_RAM_KEEP_GIB=${modelForm.strata_ram_keep_gib || "5"}`,
      `strata --serve --port ${strataPort}`,
      `--max-context ${modelForm["ctx-size"] || "262144"}`,
      `--kv ${modelForm.strata_kv || "int8"}`,
    ];
    if (modelForm.strata_kv_grow) parts.push("--kv-grow");
    if (modelForm.strata_kv_resident && String(modelForm.strata_kv_resident) !== "0") {
      parts.push(`--kv-resident ${modelForm.strata_kv_resident}`);
    }
    if (modelForm.strata_prompt_cache_spread) parts.push("--prompt-cache-spread");
    if (modelForm.strata_vram_elastic) parts.push("--vram-elastic");
    if (modelForm.strata_batch_mtp) parts.push("--batch-mtp");
    if (Number(modelForm.strata_parallel || 1) > 1) parts.push(`--parallel ${modelForm.strata_parallel}`);
    parts.push(
      `--prefill ${modelForm.strata_prefill || "4096"}`,
      `--expert-cache ${modelForm.strata_expert_cache || "auto"}`,
      `--vram-reserve-mib ${modelForm.strata_vram_reserve || "512"}`,
      `--spec ${modelForm.strata_spec ?? "3"}`,
      `--spec-min-p ${modelForm.strata_spec_min_p || "0.5"}`
    );
    if (modelForm.strata_vision) parts.push("--vision");
    const existing = new Set(parts.map((x) => x.split(" ")[0]));
    const ua = Array.isArray(sc?.user_args) ? sc.user_args : [];
    for (let i = 0; i < ua.length; i += 1) {
      const tok = String(ua[i] ?? "").trim();
      if (!tok.startsWith("--")) continue;
      const next = ua[i + 1] !== undefined && !String(ua[i + 1]).startsWith("--") ? String(ua[i + 1]) : null;
      if (!existing.has(tok)) {
        parts.push(next !== null ? `${tok} ${next}` : tok);
        existing.add(tok);
      }
      if (next !== null) i += 1;
    }
    return parts.join(" ");
  }, [modelForm, strataPort, sc]);

  const filteredStrataModels = useMemo(() => {
    const q = modelSearch.trim().toLocaleLowerCase("tr-TR");
    if (!q) return strataModels;
    return strataModels.filter((m) => {
      const hay = `${m.name || ""} ${m.id || ""} ${m.quant || ""} ${m.strata_config?.shape_title || ""} ${m.strata_config?.model_name || ""}`.toLocaleLowerCase("tr-TR");
      return hay.includes(q);
    });
  }, [strataModels, modelSearch]);

  return (
    <div className="flex flex-col gap-3 pb-6 shrink-0">
      {/* 1. Birleşik Motor & Sistem Durum Paneli */}
      <div className="rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden shrink-0 divide-y divide-[var(--border-subtle)]">
        {/* Satır 1: Motor Seçici + Canlı Durum + Servis & Sürüm Kontrolleri */}
        <div className="px-4 py-2.5 flex flex-wrap lg:flex-nowrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 min-w-0 flex-1">
            <div className="shrink-0">
              <SegmentedControl
                value={engineTab}
                onChange={setEngineTab}
                options={[
                  { value: "strata", label: `Strata :${strataPort}` },
                  { value: "cloud", label: "Bulut API" },
                ]}
              />
            </div>

            {engineTab === "strata" && (
              <div className="flex items-center gap-2 px-2.5 py-1 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] min-w-0 max-w-full lg:max-w-[340px] xl:max-w-[420px]">
                <StatusDot
                  state={strataUp ? "on" : strataStarting ? "warn" : "off"}
                  pulse={strataUp || strataStarting}
                  className="w-2 h-2 shrink-0"
                />
                <span className="text-[12px] font-medium text-[var(--text-primary)] shrink-0">{stateLabel}</span>
                {(strataUp || strataStarting) && runningModelLabel && (
                  <span
                    className="text-[11.5px] font-mono text-[var(--success-text)] pl-1.5 border-l border-[var(--border-subtle)] truncate"
                    title={runningModelLabel}
                  >
                    {runningModelLabel}
                  </span>
                )}
                {strataUp && strataLive && strataLive.ctx_limit > 0 && (
                  <span className="hidden xl:inline text-[11.5px] font-mono text-[var(--text-muted)] pl-1.5 border-l border-[var(--border-subtle)] shrink-0">
                    {Number(strataLive.ctx_used || 0).toLocaleString("tr-TR")} / {fmtCtxShort(strataLive.ctx_limit)}
                  </span>
                )}
                {strataUp && (
                  <span className="text-[10.5px] font-mono px-1.5 py-0.5 rounded-md bg-[var(--accent-soft)] text-[var(--accent-text)] shrink-0">
                    {strataManaged ? "Minus" : "Harici"}
                  </span>
                )}
              </div>
            )}
          </div>

          {engineTab === "strata" && (
            <div className="flex flex-wrap items-center gap-1.5 shrink-0">
              {strataUp ? (
                <>
                  {hasProfile && !isSelectedRunning ? (
                    <Button
                      size="sm"
                      variant="primary"
                      className="!h-8 !rounded-xl"
                      disabled={isBusy("svc_strata")}
                      onClick={() => svcAction("strata", "restart")}
                    >
                      <Play className="w-3.5 h-3.5 fill-current" />
                      Bu Modele Geç
                    </Button>
                  ) : (
                    <Button
                      size="sm"
                      variant="secondary"
                      className="!h-8 !rounded-xl"
                      disabled={isBusy("svc_strata")}
                      onClick={() => svcAction("strata", "restart")}
                    >
                      <RotateCcw className="w-3.5 h-3.5" />
                      Yenile
                    </Button>
                  )}
                  <Button
                    size="sm"
                    variant="danger"
                    className="!h-8 !rounded-xl"
                    disabled={isBusy("svc_strata")}
                    onClick={() => svcAction("strata", "stop")}
                  >
                    <Square className="w-3 h-3 fill-current" />
                    Durdur
                  </Button>
                </>
              ) : strataStarting ? (
                <Button
                  size="sm"
                  variant="danger"
                  className="!h-8 !rounded-xl"
                  disabled={isBusy("svc_strata")}
                  onClick={() => svcAction("strata", "stop")}
                >
                  <Square className="w-3 h-3 fill-current" />
                  İptal
                </Button>
              ) : (
                <Button
                  size="sm"
                  variant="primary"
                  className="!h-8 !rounded-xl"
                  disabled={isBusy("svc_strata") || !hasProfile}
                  onClick={() => svcAction("strata", "start")}
                >
                  <Play className="w-3.5 h-3.5 fill-current" />
                  Başlat
                </Button>
              )}

              <div className="flex items-center gap-1 pl-2 ml-0.5 border-l border-[var(--border-subtle)]">
                <Button
                  size="sm"
                  variant={updateCheckBusy ? "secondary" : "ghost"}
                  className="!h-8 !rounded-xl !px-2.5"
                  data-tip="Resmi Strata güncelleme feed'ini kontrol et"
                  disabled={updateCheckBusy}
                  onClick={runCheckStrataUpdates}
                >
                  <RefreshCw className={`w-3.5 h-3.5 ${updateCheckBusy ? "animate-spin text-[var(--accent-text)]" : ""}`} />
                  {updateCheckBusy ? "Denetleniyor…" : "Güncelleme"}
                </Button>
                {rollbackConfirm ? (
                  <div className="inline-flex items-center gap-1 rounded-full border border-[var(--warning-border)] bg-[var(--warning-soft)]/50 px-1 py-0.5">
                    <button
                      type="button"
                      disabled={rollbackBusy}
                      onClick={runRollbackStrata}
                      className="h-6 px-2.5 rounded-full text-[11px] font-semibold bg-[var(--warning)] text-[#111318] hover:brightness-110 transition cursor-pointer disabled:opacity-50"
                    >
                      {rollbackBusy ? "Dönülüyor…" : "Geri Dön"}
                    </button>
                    <button
                      type="button"
                      onClick={() => setRollbackConfirm(false)}
                      className="h-6 px-2 rounded-full text-[11px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition cursor-pointer"
                    >
                      İptal
                    </button>
                  </div>
                ) : (
                  <Button
                    size="sm"
                    variant="ghost"
                    className="!h-8 !rounded-xl !px-2.5 text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                    data-tip="Önceki Strata motor sürümüne dön"
                    disabled={rollbackBusy || isBusy("svc_strata")}
                    onClick={() => setRollbackConfirm(true)}
                  >
                    <Undo2 className="w-3.5 h-3.5" />
                    Rollback
                  </Button>
                )}
              </div>
            </div>
          )}
        </div>

        {/* Satır 2: 3x2 Ferah Donanım & SSD I/O Telemetri Izgarası (GPU/Watt, VRAM, CPU, RAM, Disk, SSD I/O) */}
        <div className="p-2.5 bg-[var(--bg-canvas)]/25 grid grid-cols-2 lg:grid-cols-3 gap-2">
          {/* 1. GPU Yük + Sıcaklık + Watt */}
          {(() => {
            const barColor = gpuUtilPct >= 90 ? "bg-[var(--warning)]" : "bg-[var(--accent)]";
            const gpuTip = [
              gpu?.name || "GPU",
              `Yük: %${gpuUtilPct}`,
              gpu?.temp_c !== undefined ? `Sıcaklık: ${Math.round(gpu.temp_c)}°C` : null,
              gpuPowerW !== null ? `Güç: ${gpuPowerW} W` : null,
              gpu?.clock_mhz ? `Saat: ${Math.round(gpu.clock_mhz)} MHz` : null,
            ].filter(Boolean).join(" · ");
            return (
              <div title={gpuTip} className="rounded-xl bg-[var(--bg-canvas)]/70 border border-[var(--border-subtle)] px-3 py-2 flex flex-col gap-1.5 min-w-0">
                <div className="flex items-center justify-between gap-2 text-[11px]">
                  <span className="inline-flex items-center gap-1.5 font-medium text-[var(--text-secondary)] min-w-0">
                    <Zap className="w-3.5 h-3.5 text-[var(--warning-text)] shrink-0" />
                    <span>GPU</span>
                    {gpu?.temp_c !== undefined && (
                      <span className="font-mono text-[10.5px] text-[var(--info-text)] whitespace-nowrap">
                        {Math.round(gpu.temp_c)}°C
                      </span>
                    )}
                    {gpuPowerW !== null && (
                      <span className="font-mono text-[10.5px] text-[var(--warning-text)] whitespace-nowrap">
                        {gpuPowerW}W
                      </span>
                    )}
                  </span>
                  <span className="font-mono tabular text-[var(--text-primary)] whitespace-nowrap shrink-0">
                    %{gpuUtilPct}
                  </span>
                </div>
                <div className="h-1.5 w-full rounded-full bg-[var(--bg-surface)] border border-[var(--border-subtle)]/60 overflow-hidden">
                  <div
                    className={`h-full rounded-full transition-all duration-300 ${barColor}`}
                    style={{ width: `${gpuUtilPct}%`, minWidth: gpuUtilPct > 0 ? "4px" : undefined }}
                  />
                </div>
              </div>
            );
          })()}

          {/* 2. VRAM */}
          {(() => {
            const pct = Math.min(100, Math.max(0, Number(vramPct) || 0));
            const barColor = pct >= 90 ? "bg-[var(--danger)]" : pct >= 75 ? "bg-[var(--warning)]" : "bg-[var(--accent)]";
            return (
              <div className="rounded-xl bg-[var(--bg-canvas)]/70 border border-[var(--border-subtle)] px-3 py-2 flex flex-col gap-1.5 min-w-0">
                <div className="flex items-center justify-between gap-2 text-[11px]">
                  <span className="inline-flex items-center gap-1.5 font-medium text-[var(--text-secondary)]">
                    <HardDrive className="w-3.5 h-3.5 text-[var(--accent-text)] shrink-0" />
                    <span>VRAM</span>
                  </span>
                  <span className="font-mono tabular text-[var(--text-primary)] whitespace-nowrap shrink-0">
                    {vramUsedGb ? `${vramUsedGb}/${vramTotalGb}G` : "—"}
                    <span className="text-[var(--text-muted)] ml-1.5">%{pct}</span>
                  </span>
                </div>
                <div className="h-1.5 w-full rounded-full bg-[var(--bg-surface)] border border-[var(--border-subtle)]/60 overflow-hidden">
                  <div className={`h-full rounded-full transition-all duration-300 ${barColor}`} style={{ width: `${pct}%` }} />
                </div>
              </div>
            );
          })()}

          {/* 3. CPU */}
          {(() => {
            const barColor = cpuPct >= 90 ? "bg-[var(--danger)]" : cpuPct >= 75 ? "bg-[var(--warning)]" : "bg-[var(--info)]";
            const cpuTempC = cpu?.temp_c !== undefined && cpu?.temp_c !== null ? Math.round(cpu.temp_c) : null;
            const cpuPowerW = cpu?.power_w !== undefined && cpu?.power_w !== null ? Math.round(cpu.power_w) : null;
            return (
              <div className="rounded-xl bg-[var(--bg-canvas)]/70 border border-[var(--border-subtle)] px-3 py-2 flex flex-col gap-1.5 min-w-0">
                <div className="flex items-center justify-between gap-2 text-[11px]">
                  <span className="inline-flex items-center gap-1.5 font-medium text-[var(--text-secondary)]">
                    <Cpu className="w-3.5 h-3.5 text-[var(--info-text)] shrink-0" />
                    <span>CPU</span>
                    {cpuTempC !== null && (
                      <span className="font-mono text-[10.5px] text-[var(--info-text)] whitespace-nowrap">
                        {cpuTempC}°C
                      </span>
                    )}
                    {cpuPowerW !== null && (
                      <span className="font-mono text-[10.5px] text-[var(--warning-text)] whitespace-nowrap">
                        {cpuPowerW}W
                      </span>
                    )}
                  </span>
                  <span className="font-mono tabular text-[var(--text-primary)] whitespace-nowrap shrink-0">
                    %{cpuPct}
                  </span>
                </div>
                <div className="h-1.5 w-full rounded-full bg-[var(--bg-surface)] border border-[var(--border-subtle)]/60 overflow-hidden">
                  <div
                    className={`h-full rounded-full transition-all duration-300 ${barColor}`}
                    style={{ width: `${cpuPct}%`, minWidth: cpuPct > 0 ? "4px" : undefined }}
                  />
                </div>
              </div>
            );
          })()}

          {/* 4. Sistem RAM */}
          {(() => {
            const pct = Math.min(100, Math.max(0, Number(ramPct) || 0));
            const barColor = pct >= 90 ? "bg-[var(--danger)]" : pct >= 75 ? "bg-[var(--warning)]" : "bg-[var(--success)]";
            return (
              <div className="rounded-xl bg-[var(--bg-canvas)]/70 border border-[var(--border-subtle)] px-3 py-2 flex flex-col gap-1.5 min-w-0">
                <div className="flex items-center justify-between gap-2 text-[11px]">
                  <span className="inline-flex items-center gap-1.5 font-medium text-[var(--text-secondary)]">
                    <Layers className="w-3.5 h-3.5 text-[var(--success-text)] shrink-0" />
                    <span>RAM</span>
                  </span>
                  <span className="font-mono tabular text-[var(--text-primary)] whitespace-nowrap shrink-0">
                    {ram ? `${ram.used_gb}/${ram.total_gb}G` : "—"}
                    <span className="text-[var(--text-muted)] ml-1.5">%{pct}</span>
                  </span>
                </div>
                <div className="h-1.5 w-full rounded-full bg-[var(--bg-surface)] border border-[var(--border-subtle)]/60 overflow-hidden">
                  <div className={`h-full rounded-full transition-all duration-300 ${barColor}`} style={{ width: `${pct}%` }} />
                </div>
              </div>
            );
          })()}

          {/* 5. Disk Kullanımı */}
          {(() => {
            const pct = Math.min(100, Math.max(0, Number(diskPct) || 0));
            const barColor = pct >= 90 ? "bg-[var(--danger)]" : pct >= 80 ? "bg-[var(--warning)]" : "bg-[var(--info)]";
            return (
              <div className="rounded-xl bg-[var(--bg-canvas)]/70 border border-[var(--border-subtle)] px-3 py-2 flex flex-col gap-1.5 min-w-0">
                <div className="flex items-center justify-between gap-2 text-[11px]">
                  <span className="inline-flex items-center gap-1.5 font-medium text-[var(--text-secondary)]">
                    <Database className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
                    <span>Disk {disk?.drive || "C:"}</span>
                  </span>
                  <span className="font-mono tabular text-[var(--text-primary)] whitespace-nowrap shrink-0">
                    {disk?.total_gb ? `${Math.round(disk.used_gb)}/${Math.round(disk.total_gb)}G` : ""}
                    <span className="text-[var(--text-muted)] ml-1.5">%{pct}</span>
                  </span>
                </div>
                <div className="h-1.5 w-full rounded-full bg-[var(--bg-surface)] border border-[var(--border-subtle)]/60 overflow-hidden">
                  <div className={`h-full rounded-full transition-all duration-300 ${barColor}`} style={{ width: `${pct}%` }} />
                </div>
              </div>
            );
          })()}

          {/* 6. SSD I/O Koruma & Bant Genişliği */}
          {engineTab === "strata" && (() => {
            const readMb = Number(ioGuard?.telemetry?.read_mb_s || 0);
            const writeMb = Number(ioGuard?.telemetry?.write_mb_s || 0);
            const readBytes = ioGuard?.telemetry?.read_bytes_s ?? Math.round(readMb * 1048576);
            const writeBytes = ioGuard?.telemetry?.write_bytes_s ?? Math.round(writeMb * 1048576);
            const readText = fmtTaskMgrSpeed(readBytes);
            const writeText = fmtTaskMgrSpeed(writeBytes);
            const limitMb = Math.max(1, Number(ioGuard?.config?.max_mb_s ?? 800));
            const enabled = Boolean(ioGuard?.config?.enabled);
            const ioPct = Math.min(100, Math.round(((readMb + writeMb) / limitMb) * 100));
            const hasActivity = readBytes >= 1024 || writeBytes >= 1024;
            const ioBarColor = ioGuard?.telemetry?.throttling
              ? "bg-[var(--warning)]"
              : enabled
                ? "bg-[var(--accent)]"
                : "bg-[var(--text-muted)]/40";
            return (
              <div
                className="rounded-xl bg-[var(--bg-canvas)]/70 border border-[var(--border-subtle)] px-3 py-2 flex flex-col gap-1.5 min-w-0"
                title={`SSD I/O · Okuma: ${readText} · Yazma: ${writeText} · Limit: ${limitMb} MB/sn · Toplam: ${Number(ioGuard?.telemetry?.total_read_gb || 0).toFixed(2)} GB oku / ${Number(ioGuard?.telemetry?.total_write_gb || 0).toFixed(2)} GB yaz`}
              >
                <div className="flex items-center justify-between gap-2 text-[11px] min-w-0">
                  <div className="inline-flex items-center gap-1.5 min-w-0">
                    <span className="font-medium text-[var(--text-secondary)] whitespace-nowrap">SSD I/O</span>
                    <button
                      type="button"
                      disabled={ioGuardBusy}
                      onClick={() => updateIoGuard({ enabled: !enabled })}
                      title={enabled ? "SSD I/O korumasını kapat" : "SSD I/O korumasını aç"}
                      className={`inline-flex items-center gap-1 h-4 px-1.5 rounded-full text-[10px] font-medium border transition cursor-pointer shrink-0 disabled:opacity-50 ${
                        enabled
                          ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                          : "bg-[var(--bg-surface)] border-[var(--border)] text-[var(--text-muted)] hover:text-[var(--text-secondary)]"
                      }`}
                    >
                      <span className={`w-1.5 h-1.5 rounded-full ${enabled ? "bg-[var(--accent)]" : "bg-[var(--text-muted)]"}`} />
                      {enabled ? "Açık" : "Kapalı"}
                    </button>
                  </div>
                  <span className="font-mono tabular text-[10.5px] text-[var(--text-primary)] whitespace-nowrap shrink-0">
                    {readText} <span className="text-[var(--text-muted)]">/</span> {writeText}
                  </span>
                </div>
                <div className="h-1.5 w-full rounded-full bg-[var(--bg-surface)] border border-[var(--border-subtle)]/60 overflow-hidden">
                  <div
                    className={`h-full rounded-full transition-all duration-300 ${ioBarColor}`}
                    style={{ width: `${ioPct}%`, minWidth: hasActivity ? "4px" : undefined }}
                  />
                </div>
              </div>
            );
          })()}
        </div>
      </div>

      {/* Canlı Yükleme Log Şeridi */}
      {engineTab === "strata" && strataStarting && strataLogTail.length > 0 && (
        <div className="rounded-xl border border-[var(--accent-border)] bg-[var(--accent-soft)]/35 px-4 py-2 flex items-center gap-2.5 text-[12px] font-mono text-[var(--text-primary)] shrink-0">
          <StatusDot state="warn" pulse className="w-2 h-2 shrink-0" />
          <span className="truncate">{strataLogTail[strataLogTail.length - 1]}</span>
        </div>
      )}

      {engineTab === "cloud" ? (
        <div className="flex flex-col">
          <CloudProvidersCard onActivated={() => onRefreshStatus?.()} toast={toast} />
        </div>
      ) : (
        <div className="flex flex-col gap-3">
          {/* 2. Strata Modeller Bölümü (Model Ekle + Sabit 3 Sütunlu Kart Izgarası) */}
          <div className="rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden">
            <div className={`px-3.5 py-2 bg-[var(--bg-canvas)]/35 flex flex-wrap items-center justify-between gap-2 ${!modelsCollapsed || importOpen ? "border-b border-[var(--border-subtle)]" : ""}`}>
              <div className="flex items-center gap-2 min-w-0">
                <Cpu className="w-3.5 h-3.5 text-[var(--accent-text)] shrink-0" />
                <span className="text-[12.5px] font-semibold text-[var(--text-primary)]">Modeller</span>
                <span className="text-[10.5px] font-mono px-1.5 py-0.5 rounded-md bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-muted)]">
                  {strataModels.length}
                </span>
                {activeStrataModel && modelsCollapsed && (
                  <span className="text-[11.5px] text-[var(--text-secondary)] truncate pl-1.5 border-l border-[var(--border-subtle)]">
                    Seçili: <strong className="text-[var(--text-primary)] font-medium">{sc?.model_name || sc?.shape_title || activeStrataModel.name}</strong>
                  </span>
                )}
              </div>
              <div className="flex items-center gap-2">
                {!modelsCollapsed && strataModels.length > 4 && (
                  <div className="relative">
                    <Search className="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none" />
                    <input
                      value={modelSearch}
                      onChange={(e) => setModelSearch(e.target.value)}
                      placeholder="Model filtrele…"
                      className="ui-input !h-7 !pl-7 !pr-2.5 !rounded-lg text-[11.5px] w-44"
                    />
                  </div>
                )}
                <button
                  type="button"
                  onClick={() => {
                    setImportOpen((v) => !v);
                    if (modelsCollapsed) setModelsCollapsed(false);
                  }}
                  className={`h-7 px-2.5 rounded-lg text-[11.5px] font-medium inline-flex items-center gap-1.5 transition cursor-pointer ${
                    importOpen
                      ? "bg-[var(--accent-soft)] text-[var(--accent-text)] border border-[var(--accent-border)]"
                      : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] border border-transparent"
                  }`}
                >
                  <FolderPlus className="w-3.5 h-3.5" />
                  Model Ekle
                </button>
                <button
                  type="button"
                  onClick={() => setModelsCollapsed((v) => !v)}
                  className="h-7 px-2 rounded-lg text-[11.5px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] inline-flex items-center gap-1 transition cursor-pointer"
                >
                  {modelsCollapsed ? <ChevronDown className="w-3.5 h-3.5" /> : <ChevronUp className="w-3.5 h-3.5" />}
                  {modelsCollapsed ? "Göster" : "Daralt"}
                </button>
              </div>
            </div>

            {/* Yeni Model Ekleme Çekmecesi (Modeller bölümünün hemen içinde) */}
            {importOpen && (
              <div className="p-4 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 space-y-3">
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <FolderSearch className="w-4 h-4 text-[var(--accent-text)]" />
                    <span className="text-[13px] font-semibold">Yeni Strata Modeli Ekle · Otomatik & Manuel Rol Atama</span>
                  </div>
                  <button
                    type="button"
                    onClick={() => setImportOpen(false)}
                    className="p-1 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer"
                  >
                    <X className="w-4 h-4" />
                  </button>
                </div>

                <div className="flex flex-col sm:flex-row gap-2">
                  <input
                    value={importPath}
                    onChange={(e) => setImportPath(e.target.value)}
                    placeholder="Model klasörü veya .gguf / .strata yolu (ör. C:\Users\...\models\qwen4-35b-a3b)"
                    className="flex-1 ui-input !h-9 !rounded-xl font-mono text-[12px]"
                  />
                  <Button
                    size="sm"
                    variant="secondary"
                    className="!h-9 !rounded-xl shrink-0"
                    disabled={Boolean(pickingKey)}
                    onClick={() =>
                      pickPath(
                        "folder",
                        "Strata Model Klasörü Seç",
                        importPath,
                        (p) => {
                          setImportPath(p);
                          runScanPath(p);
                        },
                        "import_folder"
                      )
                    }
                  >
                    <FolderOpen className="w-3.5 h-3.5" />
                    {pickingKey === "import_folder" ? "Açılıyor…" : "Klasör Seç"}
                  </Button>
                  <Button
                    size="sm"
                    variant="secondary"
                    className="!h-9 !rounded-xl shrink-0"
                    disabled={scanBusy || !importPath.trim()}
                    onClick={() => runScanPath()}
                  >
                    <FolderSearch className="w-3.5 h-3.5" />
                    {scanBusy ? "Taranıyor…" : "Otomatik Tara"}
                  </Button>
                  <Button
                    size="sm"
                    variant="primary"
                    className="!h-9 !rounded-xl shrink-0"
                    disabled={adoptBusy || !importPath.trim()}
                    onClick={runAdoptProfile}
                  >
                    <CheckCircle2 className="w-3.5 h-3.5" />
                    {adoptBusy ? "Oluşturuluyor…" : "Profil Oluştur"}
                  </Button>
                </div>

                <div className="text-[11.5px] text-[var(--text-muted)] leading-snug">
                  Strata yalnızca dosya başlıklarını (GGUF / .strata / safetensors) salt-okunur okuyarak <b>ana model, shard2/PLE, görsel (mmproj), MTP taslak ve Loop</b> dosyalarını otomatik tanır; dosyalarınızı kopyalamaz veya değiştirmez. Standart <code className="font-mono">.gguf</code> LoRA adaptörleri Strata motorunda desteklenmez (sonraki aşamada <code className="font-mono">llama.cpp :18081</code> altında yer alacak).
                </div>

                {scanError && (
                  <div className="rounded-xl border border-[var(--danger)]/40 bg-[var(--danger)]/10 px-3 py-2 text-[12px] text-[var(--danger)]">
                    {scanError}
                  </div>
                )}

                {scanResult && (
                  <div className="space-y-2.5 pt-1 border-t border-[var(--border-subtle)]">
                    {Array.isArray(scanResult.builds) && scanResult.builds.length > 0 && (
                      <div className="flex flex-wrap items-center gap-2">
                        {scanResult.builds.map((b, i) => (
                          <span
                            key={`${b.family}-${b.model}-${i}`}
                            className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border)] text-[12px]"
                          >
                            <Badge tone={b.can_start ? "success" : "warning"}>
                              {b.can_start ? "Başlatılabilir" : "Eksik Dosya"}
                            </Badge>
                            <span className="font-mono font-medium">{b.family} / {b.model}</span>
                            {Array.isArray(b.missing) && b.missing.length > 0 && (
                              <span className="text-[11px] text-[var(--warning)]">Eksik: {b.missing.join(", ")}</span>
                            )}
                          </span>
                        ))}
                      </div>
                    )}

                    {Array.isArray(scanResult.files) && scanResult.files.length > 0 && (
                      <div className="max-h-40 overflow-y-auto rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)] divide-y divide-[var(--border-subtle)]">
                        {scanResult.files.map((f, idx) => {
                          const rm = ROLE_META[String(f.role || "other").toLowerCase()] || ROLE_META.other;
                          return (
                            <div key={`${f.path}-${idx}`} className="px-3 py-1.5 flex items-center justify-between gap-2 text-[11.5px]">
                              <div className="flex items-center gap-2 min-w-0">
                                <Badge tone={rm.tone}>{rm.label}</Badge>
                                <span className="font-mono truncate text-[var(--text-primary)]" title={f.path}>{f.name}</span>
                              </div>
                              <div className="flex items-center gap-2 shrink-0 font-mono text-[var(--text-muted)]">
                                {f.family && <span>{f.family}</span>}
                                <span>{fmtBytesGb(f.bytes)}</span>
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    )}
                  </div>
                )}

                <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
                  <button
                    type="button"
                    onClick={() => setShowManualRoles((v) => !v)}
                    className="text-[12px] font-medium text-[var(--accent-text)] hover:underline cursor-pointer"
                  >
                    {showManualRoles ? "− Manuel Rol ve Etiket Ayarlarını Gizle" : "+ Manuel Dosya Rolü & Özel Etiket Atama (Opsiyonel)"}
                  </button>
                  <div className="flex items-center gap-2">
                    <span className="text-[11.5px] text-[var(--text-muted)]">Görsel:</span>
                    <PillGroup
                      value={adoptForm.vision}
                      onChange={(v) => setAdoptForm({ ...adoptForm, vision: v })}
                      options={VISION_ADOPT_OPTS}
                    />
                  </div>
                </div>

                {showManualRoles && (
                  <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5 pt-2 border-t border-[var(--border-subtle)]">
                    <div className="space-y-1">
                      <label className="text-[11px] text-[var(--text-muted)]">Model Ailesi (--family)</label>
                      <select
                        value={adoptForm.family}
                        onChange={(e) => setAdoptForm({ ...adoptForm, family: e.target.value })}
                        className="w-full ui-input !h-8 !rounded-xl text-[12px]"
                      >
                        {STRATA_FAMILIES.map((f) => (
                          <option key={f.val} value={f.val}>{f.label}</option>
                        ))}
                      </select>
                    </div>
                    <div className="space-y-1">
                      <label className="text-[11px] text-[var(--text-muted)]">Yapı / Boyut (--model) & Özel Etiket (--custom-label)</label>
                      <div className="flex gap-1.5">
                        <input
                          value={adoptForm.model}
                          onChange={(e) => setAdoptForm({ ...adoptForm, model: e.target.value })}
                          placeholder="IQ3_XXS / Q4_K_XL"
                          className="w-1/2 ui-input !h-8 !rounded-xl font-mono text-[12px]"
                        />
                        <input
                          value={adoptForm.custom_label}
                          onChange={(e) => setAdoptForm({ ...adoptForm, custom_label: e.target.value })}
                          placeholder="Özel ad (opsiyonel)"
                          className="w-1/2 ui-input !h-8 !rounded-xl font-mono text-[12px]"
                        />
                      </div>
                    </div>
                    {[
                      { key: "shard1", label: "Shard 1 / Ana Model", ph: "Otomatik algılanır veya seçin" },
                      { key: "shard2", label: "Shard 2 / PLE (Opsiyonel · tek dosyalıysa boş)", ph: "Yoksa boş bırakın" },
                      { key: "mmproj", label: "Görsel Projektör (mmproj · Opsiyonel)", ph: "mmproj-*.gguf yolu" },
                      { key: "mtp", label: "MTP Taslak Katmanı (Opsiyonel)", ph: "mtp dosyası (opsiyonel)" },
                    ].map((row) => (
                      <div key={row.key} className="space-y-1">
                        <label className="text-[11px] text-[var(--text-muted)]">{row.label}</label>
                        <div className="flex gap-1.5">
                          <input
                            value={adoptForm[row.key]}
                            onChange={(e) => setAdoptForm({ ...adoptForm, [row.key]: e.target.value })}
                            placeholder={row.ph}
                            className="flex-1 min-w-0 ui-input !h-8 !rounded-xl font-mono text-[11.5px]"
                          />
                          <Button
                            size="sm"
                            variant="secondary"
                            className="!h-8 !px-2.5 !rounded-xl shrink-0"
                            disabled={Boolean(pickingKey)}
                            data-tip="Dosya seç"
                            onClick={() =>
                              pickPath(
                                "file",
                                `${row.label} Seç`,
                                adoptForm[row.key] || importPath || "",
                                (p) => setAdoptForm((prev) => ({ ...prev, [row.key]: p })),
                                `adopt_${row.key}`
                              )
                            }
                          >
                            <FolderOpen className="w-3.5 h-3.5" />
                          </Button>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}

            {!modelsCollapsed && (
              strataModels.length === 0 ? (
                <div className="p-5">
                  <EmptyState
                    icon={Cpu}
                    title="Strata modeli bulunamadı"
                    desc="~/.cache/huggingface/hub/models altında Strata paketi yok."
                  />
                </div>
              ) : filteredStrataModels.length === 0 ? (
                <div className="px-4 py-4 text-[12px] text-[var(--text-muted)] text-center">
                  “{modelSearch}” ile eşleşen model bulunamadı.
                </div>
              ) : (
                <div className="p-2.5 grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2">
                  {filteredStrataModels.map((m) => {
                    const isSel = activeStrataModel?.id === m.id && activeStrataModel?.path === m.path;
                    const cfg = m.strata_config || null;
                    const isRunning = isModelRunning(m);
                    const isStarting = isModelStarting(m);
                    const cleanName = cfg?.shape_title || (m.name || "").replace(/^Strata\s*[—-]\s*/i, "");
                    const modelSubId = cfg?.model_name && cfg.model_name.toLowerCase() !== cleanName.toLowerCase() ? cfg.model_name : "";
                    const fullTip = [cleanName, modelSubId, m.quant, `${m.size_gb} GB`, cfg ? `${fmtCtxShort(cfg.max_context)} · KV ${cfg.kv}` : ""].filter(Boolean).join(" · ");
                    return (
                      <button
                        key={`${m.id}-${m.path}`}
                        type="button"
                        title={fullTip}
                        onClick={() => selectModelForEdit(m)}
                        className={`group text-left rounded-xl border px-3 py-2 transition cursor-pointer flex flex-col gap-1 min-w-0 ${
                          isSel && isRunning
                            ? "bg-[var(--success-soft)]/30 border-[var(--success-border)] ring-1 ring-[var(--success)]/45"
                            : isSel
                              ? "bg-[var(--accent-soft)]/35 border-[var(--accent-border)] ring-1 ring-[var(--accent)]/40"
                              : isRunning
                                ? "bg-[var(--success-soft)]/25 border-[var(--success-border)]/75 hover:border-[var(--success-border)]"
                                : "bg-[var(--bg-canvas)]/55 border-[var(--border-subtle)] hover:bg-[var(--bg-hover)]/70 hover:border-[var(--text-muted)]/35"
                        }`}
                      >
                        <div className="flex items-center justify-between gap-1.5 min-w-0">
                          <div className="flex items-center gap-1.5 min-w-0">
                            <StatusDot
                              state={isRunning ? "on" : isStarting ? "warn" : m.has_strata_config ? "accent" : "off"}
                              pulse={isRunning || isStarting}
                              className="w-2 h-2 shrink-0"
                            />
                            <ModelBrandIcon name={cleanName || m.id} size={15} />
                            <span className="text-[12.5px] font-semibold truncate text-[var(--text-primary)]">{cleanName}</span>
                          </div>
                          {isRunning ? (
                            <span className="shrink-0 px-1.5 py-0.5 rounded-md text-[10px] font-semibold bg-[var(--success-soft)] text-[var(--success-text)] border border-[var(--success-border)]/60">
                              Çalışıyor
                            </span>
                          ) : isStarting ? (
                            <span className="shrink-0 px-1.5 py-0.5 rounded-md text-[10px] font-semibold bg-[var(--warning-soft)] text-[var(--warning-text)] border border-[var(--warning-border)]/60">
                              Yükleniyor…
                            </span>
                          ) : !m.has_strata_config ? (
                            <span className="shrink-0 px-1.5 py-0.5 rounded-md text-[10px] font-medium bg-[var(--bg-surface)] text-[var(--text-muted)] border border-[var(--border-subtle)]">
                              Profil Yok
                            </span>
                          ) : null}
                        </div>
                        <div className="flex items-center gap-1.5 text-[10.5px] font-mono text-[var(--text-muted)] truncate">
                          <span className="text-[var(--text-secondary)] shrink-0">{m.quant}</span>
                          <span>·</span>
                          <span className="shrink-0">{m.size_gb}G</span>
                          {cfg && (
                            <>
                              <span>·</span>
                              <span className="shrink-0">{fmtCtxShort(cfg.max_context)}</span>
                            </>
                          )}
                          {modelSubId && (
                            <>
                              <span>·</span>
                              <span className="truncate opacity-80">{modelSubId}</span>
                            </>
                          )}
                        </div>
                      </button>
                    );
                  })}
                </div>
              )
            )}
          </div>

          {/* 3. Tam Genişlikli 4 Sekmeli Strata Ayar Çalışma Alanı */}
          {activeStrataModel && (
            <div className="rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] flex flex-col">
              {/* Ayar Alt Sekmeleri */}
              <div className="sticky -top-4 z-20 px-4 min-h-[48px] py-1.5 rounded-t-2xl border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] flex items-center justify-between gap-3">
                <div className="flex items-center gap-1 shrink-0">
                  {[
                    { id: "general", label: "Genel & Yanıtlar", icon: Gauge },
                    { id: "memory", label: "Motor & Bellek", icon: Zap },
                    { id: "serving", label: "Hız, Görsel & Sunucu", icon: Server },
                    { id: "sampling", label: "Örnekleme & Komut", icon: Sliders },
                  ].map((t) => {
                    const Icon = t.icon;
                    const active = settingsTab === t.id;
                    return (
                      <button
                        key={t.id}
                        type="button"
                        onClick={() => setSettingsTab(t.id)}
                        className={`h-8 px-2.5 rounded-xl inline-flex items-center gap-1.5 text-[12px] font-medium whitespace-nowrap transition cursor-pointer ${
                          active
                            ? "bg-[var(--accent-soft)] text-[var(--accent-text)]"
                            : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
                        }`}
                      >
                        <Icon className="w-3.5 h-3.5 shrink-0" />
                        {t.label}
                      </button>
                    );
                  })}
                </div>
                <div
                  className="hidden lg:flex items-center gap-1.5 min-w-0 text-[11px] font-mono text-[var(--text-muted)]"
                  title={`${sc?.model_name || sc?.arch || "strata"} · 127.0.0.1:${strataPort}`}
                >
                  <span className="truncate">
                    {sc?.shape_title || sc?.arch || "strata"}
                  </span>
                  <span className="shrink-0 px-1.5 py-0.5 rounded-md bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-secondary)]">
                    :{strataPort}
                  </span>
                </div>
              </div>

              {/* Ayar Satırları (Sayfa bütün halinde kayar) */}
              <div className="divide-y divide-[var(--border-subtle)]">
                {!hasProfile && (
                  <div className="px-5 py-3 bg-[var(--warning)]/10 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 text-[12.5px] text-[var(--text-secondary)]">
                    <span>
                      Bu model için henüz hazır Strata profili yok. Klasördeki shard, mmproj ve MTP dosyalarını otomatik tarayıp tek tıkla profil oluşturabilirsiniz.
                    </span>
                    <Button
                      size="sm"
                      variant="primary"
                      className="!h-8 !rounded-xl shrink-0"
                      disabled={scanBusy || !activeStrataModel?.path}
                      onClick={() => runScanPath(activeStrataModel?.path || "")}
                    >
                      <FolderSearch className="w-3.5 h-3.5" />
                      Otomatik Tara & Profil Oluştur
                    </Button>
                  </div>
                )}

                {settingsTab === "general" && (
                  <>
                    <SettingRow
                      title="Hafıza Penceresi (Bağlam Uzunluğu)"
                      desc="Modelin tek sohbette aynı anda aklında tutabileceği en fazla metin miktarı (8K–1M)."
                    >
                      <PillGroup
                        value={modelForm["ctx-size"] || "262144"}
                        onChange={(v) => setModelForm({ ...modelForm, "ctx-size": v })}
                        options={CTX_PRESETS}
                        mono
                      />
                      <input
                        value={modelForm["ctx-size"] || ""}
                        onChange={(e) => setModelForm({ ...modelForm, "ctx-size": e.target.value })}
                        className="w-24 ui-input !h-8 !rounded-xl font-mono text-[12.5px] text-center"
                      />
                    </SettingRow>

                    <SettingRow
                      title="Maksimum Yanıt Uzunluğu"
                      desc="Modelin tek bir cevapta yazabileceği en fazla kelime parçası (token) sayısı."
                    >
                      <PillGroup
                        value={modelForm.max_tokens || "12288"}
                        onChange={(v) => setModelForm({ ...modelForm, max_tokens: v })}
                        options={MAX_TOK_PRESETS}
                        mono
                      />
                      <input
                        value={modelForm.max_tokens || ""}
                        onChange={(e) => setModelForm({ ...modelForm, max_tokens: e.target.value })}
                        className="w-20 ui-input !h-8 !rounded-xl font-mono text-[12.5px] text-center"
                      />
                    </SettingRow>

                    <SettingRow
                      title="Yanıtı Kalan Alana Sığdır"
                      desc="Açıkken istenen yanıt uzunluğu kalan hafızayı aşarsa otomatik kısaltılır; kapalıysa hata döner."
                    >
                      <ToggleSwitch
                        checked={Boolean(modelForm.strata_fit_max_tokens ?? true)}
                        onChange={(v) => setModelForm({ ...modelForm, strata_fit_max_tokens: v })}
                      />
                    </SettingRow>

                    <SettingRow
                      title="Kaynak Kullanım Profili"
                      desc={isQwen4
                        ? "Çalışma önceliği (İş / Performans). Qwen4'te canlı bellek sınırlarını aşağıdaki Ekran Kartı ve RAM Güvenlik Payı belirler."
                        : "Ekran kartı, RAM ve sistem önceliği arasındaki denge (İş / Performans)."}
                    >
                      <PillGroup
                        value={modelForm.strata_resource_profile === "performance" ? "performance" : "work"}
                        onChange={(v) => setModelForm({ ...modelForm, strata_resource_profile: v })}
                        options={RESOURCE_PROFILES}
                      />
                    </SettingRow>

                    <SettingRow
                      title="Düşünme Düzeyi"
                      desc="Kapalıyken doğrudan yanıt verir; Düşük / Yüksek / Çok Yüksek seçildiğinde adım adım düşünür."
                    >
                      <PillGroup
                        value={modelForm["reasoning-effort"] || "high"}
                        onChange={(v) => setModelForm({ ...modelForm, "reasoning-effort": v })}
                        options={effortOptions}
                      />
                    </SettingRow>

                    <SettingRow
                      title="Düşünme Sınırı"
                      desc="Her yanıtta modelin içinden düşünme bölümü için harcayabileceği üst sınır (0 = sınırsız)."
                    >
                      <PillGroup
                        value={String(modelForm.strata_reasoning_budget_tokens || "0")}
                        onChange={(v) => setModelForm({ ...modelForm, strata_reasoning_budget_tokens: v })}
                        options={REASONING_BUDGET_PRESETS}
                        mono
                      />
                      <input
                        value={modelForm.strata_reasoning_budget_tokens || "0"}
                        onChange={(e) => setModelForm({ ...modelForm, strata_reasoning_budget_tokens: e.target.value })}
                        className="w-20 ui-input !h-8 !rounded-xl font-mono text-[12.5px] text-center"
                      />
                    </SettingRow>

                    <SettingRow
                      title="Düşünme Ayarının Konumu"
                      desc={isQwen4
                        ? "Qwen4 ailesinde bu ayar her zaman sistem yönergesinin başında tutulur."
                        : "Sonda seçildiğinde düşünme düzeyi değişse bile sohbet başı önbelleği bozulmaz."}
                    >
                      {isQwen4 ? (
                        <span className="px-2.5 py-1 rounded-lg text-[11.5px] font-mono bg-[var(--surface-2)] text-[var(--text-muted)] border border-[var(--border)]">
                          Başta (Qwen4 sabit)
                        </span>
                      ) : (
                        <PillGroup
                          value={modelForm.strata_effort_position || "start"}
                          onChange={(v) => setModelForm({ ...modelForm, strata_effort_position: v })}
                          options={EFFORT_POS_OPTIONS}
                        />
                      )}
                    </SettingRow>

                    <SettingRow
                      title="Claude Uyumlu Düşünme Kuralı"
                      desc="Dış uygulamalardan gelen Claude (/v1/messages) isteklerinde düşünme belirtilmediğinde uygulanacak ayar."
                    >
                      <PillGroup
                        value={modelForm.strata_anthropic_thinking || "model"}
                        onChange={(v) => setModelForm({ ...modelForm, strata_anthropic_thinking: v })}
                        options={ANTHROPIC_THINK_OPTIONS}
                      />
                    </SettingRow>

                    <div className="px-5 py-4 space-y-2">
                      <div className="flex items-center justify-between text-[12.5px]">
                        <span className="font-medium text-[var(--text-primary)] flex items-center gap-1.5">
                          <Sparkles className="w-3.5 h-3.5 text-[var(--accent-text)]" />
                          Sohbet Hafızası Koruma Aşamaları
                        </span>
                        <span className="text-[11.5px] font-mono text-[var(--text-muted)]">
                          0–{untouchedPct}% Dokunulmaz
                        </span>
                      </div>
                      <div className="grid grid-cols-4 gap-1.5 text-[11px] font-mono">
                        <div className="px-2.5 py-1.5 rounded-lg bg-[var(--success-soft)] text-[var(--success-text)]">
                          0–{untouchedPct}% Tam Önbellek
                        </div>
                        <div className="px-2.5 py-1.5 rounded-lg bg-[var(--info-soft)] text-[var(--info-text)]">
                          %{tier1Pct} Eski Araç Temizliği
                        </div>
                        <div className="px-2.5 py-1.5 rounded-lg bg-[var(--warning-soft)] text-[var(--warning-text)]">
                          %{compactionPct} Kalıcı Özet
                        </div>
                        <div className="px-2.5 py-1.5 rounded-lg bg-[var(--danger-soft)] text-[var(--danger-text)]">
                          %{tier3Pct} Acil Bariyer
                        </div>
                      </div>
                    </div>
                  </>
                )}

                {settingsTab === "memory" && (
                  <>
                    <SettingRow
                      title="Konuşma Hafızası Formatı"
                      desc={KV_HINTS[modelForm.strata_kv] || "Sohbet geçmişinin bellekte tutulma hassasiyeti."}
                    >
                      <PillGroup
                        value={modelForm.strata_kv || "int8"}
                        onChange={(v) => setModelForm({ ...modelForm, strata_kv: v })}
                        options={kvOptions}
                        mono
                      />
                    </SettingRow>

                    <SettingRow
                      title="Esnek Konuşma Hafızası"
                      desc="Tüm hafızayı baştan ayırmak yerine sohbet uzadıkça bellek alanını kademeli büyütür (açılınca sabit pencere kapanır)."
                    >
                      <ToggleSwitch
                        checked={Boolean(modelForm.strata_kv_grow)}
                        onChange={(v) =>
                          setModelForm({
                            ...modelForm,
                            strata_kv_grow: v,
                            ...(v ? { strata_kv_resident: "0" } : {}),
                          })
                        }
                      />
                    </SettingRow>

                    <SettingRow
                      title="Sabit Ekran Kartı Penceresi"
                      desc="Uzun sohbetlerde (64K+) ekran kartında sabit tutulacak bölüm (en az 20K); açılınca esnek hafıza kapanır."
                    >
                      <PillGroup
                        value={String(modelForm.strata_kv_resident || "0")}
                        onChange={(v) =>
                          setModelForm({
                            ...modelForm,
                            strata_kv_resident: v,
                            ...(String(v) !== "0" ? { strata_kv_grow: false } : {}),
                          })
                        }
                        options={KV_RESIDENT_PRESETS}
                        mono
                      />
                    </SettingRow>

                    <SettingRow
                      title="Hızlı Yeniden Okuma Noktaları"
                      desc="Önbellek noktalarını sohbet boyunca yayar; özetleme sonrasında metnin tekrar okunmasını hızlandırır."
                    >
                      <ToggleSwitch
                        checked={Boolean(modelForm.strata_prompt_cache_spread)}
                        onChange={(v) => setModelForm({ ...modelForm, strata_prompt_cache_spread: v })}
                      />
                    </SettingRow>

                    <SettingRow
                      title="Esnek Ekran Kartı Uzman Önbelleği"
                      desc="Ekran kartı doluluk oranına göre modelin uzman belleğini çalışma sırasında otomatik ayarlar."
                    >
                      <ToggleSwitch
                        checked={Boolean(modelForm.strata_vram_elastic)}
                        onChange={(v) => setModelForm({ ...modelForm, strata_vram_elastic: v })}
                      />
                    </SettingRow>

                    <SettingRow
                      title="İlk Okuma Parça Boyutu"
                      desc="Uzun metinler okunurken tek adımda işlenen parça boyutu (auto boş belleğe göre belirler)."
                    >
                      <PillGroup
                        value={String(modelForm.strata_prefill || "4096")}
                        onChange={(v) => setModelForm({ ...modelForm, strata_prefill: v })}
                        options={PREFILL_PRESETS}
                        mono
                      />
                      <input
                        value={modelForm.strata_prefill || ""}
                        onChange={(e) => setModelForm({ ...modelForm, strata_prefill: e.target.value })}
                        placeholder="auto"
                        className="w-24 ui-input !h-8 !rounded-xl font-mono text-[12.5px] text-center"
                      />
                    </SettingRow>

                    <SettingRow
                      title="Uzman Önbelleği"
                      desc="Ekran kartında tutulacak model uzman katmanı sayısı (önerilen: auto)."
                    >
                      <PillGroup
                        value={String(modelForm.strata_expert_cache || "auto")}
                        onChange={(v) => setModelForm({ ...modelForm, strata_expert_cache: v })}
                        options={EXPERT_CACHE_PRESETS}
                        mono
                      />
                      <input
                        value={modelForm.strata_expert_cache || ""}
                        onChange={(e) => setModelForm({ ...modelForm, strata_expert_cache: e.target.value })}
                        placeholder="auto"
                        className="w-20 ui-input !h-8 !rounded-xl font-mono text-[12.5px] text-center"
                      />
                    </SettingRow>

                    <SettingRow
                      title="Ekran Kartı Güvenlik Payı"
                      desc="Windows masaüstü ve tarayıcının akıcı çalışması için ekran kartında boş bırakılan bellek (MiB)."
                    >
                      <PillGroup
                        value={String(modelForm.strata_vram_reserve || "512")}
                        onChange={(v) => setModelForm({ ...modelForm, strata_vram_reserve: v })}
                        options={VRAM_RESERVE_PRESETS}
                        mono
                      />
                      <input
                        value={modelForm.strata_vram_reserve || ""}
                        onChange={(e) => setModelForm({ ...modelForm, strata_vram_reserve: e.target.value })}
                        placeholder="512"
                        className="w-20 ui-input !h-8 !rounded-xl font-mono text-[12.5px] text-center"
                      />
                      <span className="text-[11.5px] font-mono text-[var(--text-muted)]">MiB</span>
                    </SettingRow>

                    <SettingRow
                      title="RAM Güvenlik Payı"
                      desc="Windows için ayrılan boş sistem belleği (en az 1 GiB; 0 = kapalı)."
                    >
                      <PillGroup
                        value={String(modelForm.strata_ram_keep_gib ?? "5")}
                        onChange={(v) => setModelForm({ ...modelForm, strata_ram_keep_gib: v })}
                        options={RAM_KEEP_PRESETS}
                        mono
                      />
                      <input
                        value={modelForm.strata_ram_keep_gib ?? ""}
                        onChange={(e) => setModelForm({ ...modelForm, strata_ram_keep_gib: e.target.value })}
                        placeholder="1"
                        className="w-16 ui-input !h-8 !rounded-xl font-mono text-[12.5px] text-center"
                      />
                      <span className="text-[11.5px] font-mono text-[var(--text-muted)]">GiB</span>
                    </SettingRow>

                    <SettingRow
                      title="SSD Isınma Koruması (I/O Hız Limiti)"
                      desc="Minus'un başlattığı motor süreçlerinin (Strata / llama.cpp) okuma+yazma hızını canlı ölçüp sınırlar; yeniden başlatma gerektirmez."
                    >
                      <div className="flex items-center gap-2.5 flex-wrap">
                        <Badge tone={ioGuard?.telemetry?.throttling ? "warn" : ioGuard?.config?.enabled ? "ok" : "muted"}>
                          {ioGuard?.telemetry?.throttling
                            ? "Frenleniyor"
                            : ioGuard?.config?.enabled
                            ? ioGuard?.telemetry?.active
                              ? "Aktif"
                              : "Hazır"
                            : "Kapalı"}
                        </Badge>
                        <ToggleSwitch
                          checked={Boolean(ioGuard?.config?.enabled)}
                          disabled={ioGuardBusy}
                          onChange={(v) => updateIoGuard({ enabled: v })}
                        />
                      </div>
                    </SettingRow>

                    <SettingRow
                      title="SSD Maksimum Hız (MB/s)"
                      desc="Model yüklenirken veya diskten uzman okurken SSD'nin ısınmasını önlemek için üst sınır (25–1200 MB/s, önerilen: 800 MB/s)."
                    >
                      <PillGroup
                        value={String(ioGuard?.config?.max_mb_s || 800)}
                        onChange={(v) => {
                          setIoGuardInput(v);
                          updateIoGuard({ max_mb_s: Number(v) });
                        }}
                        options={IO_GUARD_PRESETS}
                        mono
                      />
                      <input
                        value={ioGuardInput}
                        onChange={(e) => setIoGuardInput(e.target.value)}
                        onBlur={() => {
                          const n = Number(ioGuardInput);
                          if (Number.isFinite(n) && n >= 25 && n <= 1200 && n !== ioGuard?.config?.max_mb_s) {
                            updateIoGuard({ max_mb_s: Math.round(n) });
                          }
                        }}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") {
                            const n = Number(ioGuardInput);
                            if (Number.isFinite(n) && n >= 25 && n <= 1200) {
                              updateIoGuard({ max_mb_s: Math.round(n) });
                            }
                          }
                        }}
                        placeholder="800"
                        className="w-20 ui-input !h-8 !rounded-xl font-mono text-[12.5px] text-center"
                      />
                      <span className="text-[11.5px] font-mono text-[var(--text-muted)]">MB/s</span>
                    </SettingRow>

                    <SettingRow
                      title="Düşük CPU & Disk Önceliği (Kasma Önleyici)"
                      desc="SSD koruması açıkken motor sürecini BelowNormal + Düşük I/O önceliğine alır; Windows ve tarayıcı akıcı kalır."
                    >
                      <ToggleSwitch
                        checked={ioGuard?.config?.low_priority ?? true}
                        disabled={ioGuardBusy}
                        onChange={(v) => updateIoGuard({ low_priority: v })}
                      />
                    </SettingRow>

                    {ioGuard?.telemetry && (
                      <div className="px-5 py-3 bg-[var(--bg-subtle)]/40 flex flex-wrap items-center justify-between gap-2 text-[11.5px] font-mono text-[var(--text-muted)]">
                        <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
                          <span>
                            Okuma: <strong className="text-[var(--text)]">
                              {fmtTaskMgrSpeed(ioGuard.telemetry.read_bytes_s ?? Math.round((ioGuard.telemetry.read_mb_s || 0) * 1048576))}
                            </strong>
                          </span>
                          <span>
                            Yazma: <strong className="text-[var(--text)]">
                              {fmtTaskMgrSpeed(ioGuard.telemetry.write_bytes_s ?? Math.round((ioGuard.telemetry.write_mb_s || 0) * 1048576))}
                            </strong>
                          </span>
                          <span>
                            Tepe: <strong className="text-[var(--text)]">
                              {fmtTaskMgrSpeed(Math.round((ioGuard.telemetry.peak_mb_s || 0) * 1048576))}
                            </strong>
                          </span>
                          <span>
                            Toplam: <strong className="text-[var(--text)]">
                              {Number(ioGuard.telemetry.total_read_gb || 0).toFixed(2)} GB okuma / {Number(ioGuard.telemetry.total_write_gb || 0).toFixed(2)} GB yazma
                            </strong>
                          </span>
                          <span>
                            Fren: <strong className="text-[var(--text)]">
                              {ioGuard.telemetry.pause_count || 0}x ({((ioGuard.telemetry.pause_ms_total || 0) / 1000).toFixed(1)}s)
                            </strong>
                          </span>
                        </div>
                        {(ioGuard.telemetry.pause_count > 0 || ioGuard.telemetry.peak_mb_s > 0) && (
                          <button
                            type="button"
                            onClick={() => updateIoGuard({ reset_stats: true })}
                            className="text-[11px] text-[var(--text-muted)] hover:text-[var(--text)] underline"
                          >
                            Sıfırla
                          </button>
                        )}
                      </div>
                    )}
                  </>
                )}

                {settingsTab === "serving" && (
                  <>
                    <SettingRow
                      title="Hızlı Yazım Katmanı (MTP)"
                      desc="Birden fazla kelime parçasını aynı anda tahmin ederek yazmayı hızlandırır; Kapalı mod ~1 GB ekran kartı belleği açar."
                    >
                      <PillGroup
                        value={String(modelForm.strata_mtp_mode || "auto")}
                        onChange={(v) => setModelForm({ ...modelForm, strata_mtp_mode: v })}
                        options={MTP_MODE_OPTIONS}
                      />
                      <PillGroup
                        value={String(modelForm.strata_drafting || "auto")}
                        onChange={(v) => setModelForm({ ...modelForm, strata_drafting: v })}
                        options={DRAFTING_OPTIONS}
                        mono
                      />
                    </SettingRow>

                    <SettingRow
                      title="Tahmin Adımı ve Güven Eşiği"
                      desc="Her adımda kaç parça tahmin edileceği ve kabul edilecek en düşük güven oranı (0.3–0.7)."
                    >
                      <PillGroup
                        value={String(modelForm.strata_spec ?? "3")}
                        onChange={(v) => setModelForm({ ...modelForm, strata_spec: v })}
                        options={SPEC_PRESETS}
                        mono
                      />
                      <PillGroup
                        value={String(modelForm.strata_spec_min_p || "0.5")}
                        onChange={(v) => setModelForm({ ...modelForm, strata_spec_min_p: v })}
                        options={SPEC_MIN_P_PRESETS}
                        mono
                      />
                      <input
                        value={modelForm.strata_spec_min_p || "0.5"}
                        onChange={(e) => setModelForm({ ...modelForm, strata_spec_min_p: e.target.value })}
                        className="w-16 ui-input !h-8 !rounded-xl font-mono text-[12.5px] text-center"
                      />
                    </SettingRow>

                    <SettingRow
                      title="Çoklu İstek İçin Hızlı Yazım"
                      desc="Aynı anda birden fazla istek geldiğinde her biri için hızlı tahmin katmanını açar."
                    >
                      <ToggleSwitch
                        checked={Boolean(modelForm.strata_batch_mtp)}
                        onChange={(v) => setModelForm({ ...modelForm, strata_batch_mtp: v })}
                      />
                    </SettingRow>

                    <SettingRow
                      title="Görsel Okuma Desteği"
                      desc={
                        sc?.has_vision_mmproj
                          ? "Görsel modülü hazır — ekran görüntülerini ve fotoğrafları doğrudan modele okutur."
                          : "Bu profilde görsel modülü tanımlı değil."
                      }
                    >
                      <ToggleSwitch
                        checked={Boolean(modelForm.strata_vision)}
                        onChange={(v) => setModelForm({ ...modelForm, strata_vision: v })}
                      />
                    </SettingRow>

                    <SettingRow
                      title="Görsel Detay Sınırı"
                      desc="Bir görselin kaç bilgi parçasına dönüştürüleceği (yüksek değer = küçük yazıları daha net okur)."
                    >
                      <PillGroup
                        value={String(modelForm.strata_vision_tokens || "1024")}
                        onChange={(v) => setModelForm({ ...modelForm, strata_vision_tokens: v })}
                        options={VISION_TOK_PRESETS}
                        mono
                      />
                      <span className="text-[11px] font-mono text-[var(--text-muted)]">en az</span>
                      <PillGroup
                        value={String(modelForm.strata_vision_min_tokens || "0")}
                        onChange={(v) => setModelForm({ ...modelForm, strata_vision_min_tokens: v })}
                        options={VISION_MIN_TOK_PRESETS}
                        mono
                      />
                    </SettingRow>

                    <SettingRow
                      title="Aynı Anda İşlenen İstek Sayısı"
                      desc="Eşzamanlı yanıtlanacak sohbet sayısı (1–8; yüksek sayı daha fazla bellek kullanır)."
                    >
                      <PillGroup
                        value={String(modelForm.strata_parallel || "1")}
                        onChange={(v) => setModelForm({ ...modelForm, strata_parallel: v })}
                        options={PARALLEL_PRESETS}
                        mono
                      />
                    </SettingRow>

                    <SettingRow
                      title="Boşta Kapatma ve İhtiyaçta Yükleme"
                      desc="Belirli süre kullanılmazsa ekran kartı belleğini boşaltır; 'İhtiyaçta Yükle' açıkken model ilk soruda açılır."
                    >
                      <PillGroup
                        value={String(modelForm.strata_idle_unload_s || "0")}
                        onChange={(v) => setModelForm({ ...modelForm, strata_idle_unload_s: v })}
                        options={IDLE_UNLOAD_PRESETS}
                      />
                      <ToggleSwitch
                        checked={Boolean(modelForm.strata_lazy_load)}
                        onChange={(v) => setModelForm({ ...modelForm, strata_lazy_load: v })}
                        labelOn="İhtiyaçta Yükle"
                        labelOff="Hemen Yükle"
                      />
                    </SettingRow>

                    <SettingRow
                      title="Yanıt Zaman Aşımı ve İstek Kaydı"
                      desc="Motor uzun süre sessiz kalırsa isteği durdurma süresi ve son 100 isteğin izleme günlüğüne kaydedilmesi."
                    >
                      <PillGroup
                        value={String(modelForm.strata_engine_silence_s || "300")}
                        onChange={(v) => setModelForm({ ...modelForm, strata_engine_silence_s: v })}
                        options={SILENCE_PRESETS}
                        mono
                      />
                      <ToggleSwitch
                        checked={Boolean(modelForm.strata_api_monitor)}
                        onChange={(v) => setModelForm({ ...modelForm, strata_api_monitor: v })}
                        labelOn="İzleme Açık"
                        labelOff="İzleme Kapalı"
                      />
                    </SettingRow>

                    <SettingRow
                      title="Alternatif Model Adları"
                      desc="Dış programların bu modele bağlanırken kullanabileceği ek isimler (virgülle ayırın)."
                    >
                      <input
                        value={modelForm.strata_aliases || ""}
                        onChange={(e) => setModelForm({ ...modelForm, strata_aliases: e.target.value })}
                        placeholder="qwen4, local-default"
                        className="w-64 ui-input !h-8 !rounded-xl font-mono text-[12px]"
                      />
                    </SettingRow>
                  </>
                )}

                {settingsTab === "sampling" && (
                  <>
                    <SettingRow
                      title="Hızlı Örnekleme Profili"
                      desc="Kod yazımı için düşük sıcaklık, sohbet için dengeli profil önerilir."
                    >
                      <div className="flex items-center gap-1.5">
                        {SAMPLING_PRESETS.map((pr) => (
                          <button
                            key={pr.label}
                            type="button"
                            onClick={() =>
                              setModelForm({
                                ...modelForm,
                                temp: pr.temp,
                                "top-p": pr.topP,
                                "top-k": pr.topK,
                                strata_min_p: pr.minP,
                                strata_repetition_penalty: pr.repPen,
                                strata_presence_penalty: pr.presPen,
                                strata_frequency_penalty: pr.freqPen,
                                strata_penalty_last_n: pr.penaltyLastN,
                              })
                            }
                            className="h-8 px-3 rounded-xl text-[12px] font-medium border bg-[var(--bg-canvas)] border-[var(--border)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:border-[var(--accent-border)] transition cursor-pointer"
                          >
                            {pr.label}
                          </button>
                        ))}
                      </div>
                    </SettingRow>

                    <SettingRow title="Yaratıcılık (Sıcaklık)" desc="0 = en net ve tutarlı yanıt; yüksek değerler daha yaratıcı ve çeşitli yanıtlar üretir.">
                      <input
                        type="range"
                        min="0"
                        max="2"
                        step="0.05"
                        value={tempVal}
                        onChange={(e) => setModelForm({ ...modelForm, temp: e.target.value })}
                        className="w-44 accent-[var(--accent)] cursor-pointer"
                      />
                      <span className="w-12 text-right font-mono text-[12.5px] font-semibold text-[var(--accent-text)]">
                        {tempVal.toFixed(2)}
                      </span>
                    </SettingRow>

                    <SettingRow title="Kelime Seçim Eşiği (Top-P / Min-P)" desc="Düşük olasılıklı kelimeleri eleyerek yanıtların daha anlamlı kalmasını sağlar.">
                      <span className="text-[11px] font-mono text-[var(--text-muted)]">top_p</span>
                      <input
                        type="range"
                        min="0.05"
                        max="1"
                        step="0.01"
                        value={topPVal}
                        onChange={(e) => setModelForm({ ...modelForm, "top-p": e.target.value })}
                        className="w-28 accent-[var(--accent)] cursor-pointer"
                      />
                      <span className="w-10 text-right font-mono text-[12px] font-semibold text-[var(--accent-text)]">
                        {topPVal.toFixed(2)}
                      </span>
                      <span className="text-[11px] font-mono text-[var(--text-muted)] pl-2 border-l border-[var(--border-subtle)]">min_p</span>
                      <input
                        type="range"
                        min="0"
                        max="1"
                        step="0.01"
                        value={minPVal}
                        onChange={(e) => setModelForm({ ...modelForm, strata_min_p: e.target.value })}
                        className="w-28 accent-[var(--accent)] cursor-pointer"
                      />
                      <span className="w-10 text-right font-mono text-[12px] font-semibold text-[var(--accent-text)]">
                        {minPVal.toFixed(2)}
                      </span>
                    </SettingRow>

                    <SettingRow title="Aday Kelime Sayısı (Top-K · 1–64)" desc="Her adımda göz önünde bulundurulacak en olası kelime sayısı.">
                      <input
                        type="range"
                        min="1"
                        max="64"
                        step="1"
                        value={topKVal}
                        onChange={(e) => setModelForm({ ...modelForm, "top-k": e.target.value })}
                        className="w-44 accent-[var(--accent)] cursor-pointer"
                      />
                      <span className="w-12 text-right font-mono text-[12.5px] font-semibold text-[var(--accent-text)]">
                        {topKVal}
                      </span>
                    </SettingRow>

                    <SettingRow title="Tekrar Önleme Ayarları" desc="Modelin aynı cümle veya kelimeleri tekrar etmesini azaltır.">
                      <span className="text-[11px] font-mono text-[var(--text-muted)]">tekrar</span>
                      <input
                        type="range"
                        min="0.8"
                        max="2"
                        step="0.05"
                        value={repPenVal}
                        onChange={(e) => setModelForm({ ...modelForm, strata_repetition_penalty: e.target.value })}
                        className="w-20 accent-[var(--accent)] cursor-pointer"
                      />
                      <span className="w-9 text-right font-mono text-[12px]">{repPenVal.toFixed(2)}</span>
                      <span className="text-[11px] font-mono text-[var(--text-muted)] pl-2 border-l border-[var(--border-subtle)]">konu</span>
                      <input
                        type="range"
                        min="0"
                        max="2"
                        step="0.05"
                        value={presPenVal}
                        onChange={(e) => setModelForm({ ...modelForm, strata_presence_penalty: e.target.value })}
                        className="w-20 accent-[var(--accent)] cursor-pointer"
                      />
                      <span className="w-9 text-right font-mono text-[12px]">{presPenVal.toFixed(2)}</span>
                      <span className="text-[11px] font-mono text-[var(--text-muted)] pl-2 border-l border-[var(--border-subtle)]">sıklık</span>
                      <input
                        type="range"
                        min="0"
                        max="2"
                        step="0.05"
                        value={freqPenVal}
                        onChange={(e) => setModelForm({ ...modelForm, strata_frequency_penalty: e.target.value })}
                        className="w-20 accent-[var(--accent)] cursor-pointer"
                      />
                      <span className="w-9 text-right font-mono text-[12px]">{freqPenVal.toFixed(2)}</span>
                    </SettingRow>

                    <SettingRow title="Tekrar Kontrol Penceresi ve Rastgelelik Tohumu" desc="Tekrar önlemenin bakacağı son parça sayısı (en az 64) ve aynı sonucu üretmek için sabit sayı (boş = rastgele).">
                      <PillGroup
                        value={String(modelForm.strata_penalty_last_n === "0" ? "64" : modelForm.strata_penalty_last_n || "64")}
                        onChange={(v) => setModelForm({ ...modelForm, strata_penalty_last_n: v })}
                        options={PENALTY_LAST_N_PRESETS}
                        mono
                      />
                      <div className="inline-flex items-center gap-1.5 pl-2 border-l border-[var(--border-subtle)]">
                        <span className="text-[11.5px] font-mono text-[var(--text-muted)]">tohum</span>
                        <input
                          value={modelForm.strata_seed || ""}
                          onChange={(e) => setModelForm({ ...modelForm, strata_seed: e.target.value })}
                          placeholder="rastgele"
                          className="w-24 ui-input !h-8 !rounded-xl font-mono text-[12px] text-center"
                        />
                      </div>
                    </SettingRow>

                    {hasProfile && (
                      <div className="px-5 py-4 space-y-2.5">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <div className="flex items-center gap-1.5 text-[12px] font-medium text-[var(--text-secondary)]">
                            <FileCode2 className="w-3.5 h-3.5" />
                            Bağlı Model Dosyaları & Profil Yönetimi
                          </div>
                          <div className="flex items-center gap-1.5">
                            <Button
                              size="sm"
                              variant={editFilesOpen ? "secondary" : "ghost"}
                              className="!h-7 !rounded-full !px-3 !text-[11.5px]"
                              onClick={() => openEditFiles(sc)}
                            >
                              {editFilesOpen ? "Vazgeç" : "Yolları Düzenle"}
                            </Button>
                            {deleteProfileConfirm ? (
                              <div className="inline-flex items-center gap-1 rounded-full border border-[var(--danger-border)] bg-[var(--danger-soft)]/50 px-1 py-0.5">
                                <button
                                  type="button"
                                  disabled={deleteProfileBusy}
                                  onClick={() => deleteCurrentProfile(sc)}
                                  className="h-6 px-2.5 rounded-full text-[11px] font-semibold bg-[var(--danger)] text-white hover:brightness-110 transition cursor-pointer disabled:opacity-50"
                                >
                                  {deleteProfileBusy ? "Siliniyor…" : "Evet, Sil"}
                                </button>
                                <button
                                  type="button"
                                  onClick={() => setDeleteProfileConfirm(false)}
                                  className="h-6 px-2 rounded-full text-[11px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition cursor-pointer"
                                >
                                  İptal
                                </button>
                              </div>
                            ) : (
                              <Button
                                size="sm"
                                variant="danger"
                                className="!h-7 !rounded-full !px-3 !text-[11.5px]"
                                disabled={deleteProfileBusy || strataUp}
                                data-tip={strataUp ? "Önce motoru durdurun" : "Yalnızca JSON profilini siler"}
                                onClick={() => setDeleteProfileConfirm(true)}
                              >
                                <Trash2 className="w-3 h-3" />
                                Profili Sil
                              </Button>
                            )}
                          </div>
                        </div>

                        {editFilesOpen ? (
                          <div className="rounded-xl border border-[var(--accent-border)] bg-[var(--bg-canvas)] p-3 space-y-2.5">
                            <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5">
                              {[
                                { key: "shard1", label: "Shard 1 / Ana Model", ph: "Ana .gguf / .strata yolu", span: false },
                                { key: "shard2", label: "Shard 2 / PLE (Opsiyonel · tek dosyalıysa boş)", ph: "Yoksa boş bırakın", span: false },
                                { key: "mmproj", label: "Görsel (mmproj · Opsiyonel)", ph: "Yoksa boş bırakın", span: false },
                                { key: "mtp", label: "MTP Taslak (Opsiyonel)", ph: "Yoksa boş bırakın", span: false },
                                { key: "loop", label: "Loop Adaptör (Opsiyonel)", ph: "Yoksa boş bırakın", span: true },
                              ].map((row) => (
                                <div key={row.key} className={`space-y-1 ${row.span ? "md:col-span-2" : ""}`}>
                                  <label className="text-[11px] text-[var(--text-muted)]">{row.label}</label>
                                  <div className="flex gap-1.5">
                                    <input
                                      value={filePathsForm[row.key]}
                                      onChange={(e) => setFilePathsForm({ ...filePathsForm, [row.key]: e.target.value })}
                                      placeholder={row.ph}
                                      className="flex-1 min-w-0 ui-input !h-8 !rounded-lg font-mono text-[11.5px]"
                                    />
                                    <Button
                                      size="sm"
                                      variant="secondary"
                                      className="!h-8 !px-2.5 !rounded-lg shrink-0"
                                      disabled={Boolean(pickingKey)}
                                      data-tip="Dosya seç"
                                      onClick={() =>
                                        pickPath(
                                          "file",
                                          `${row.label} Seç`,
                                          filePathsForm[row.key] || activeStrataModel?.path || "",
                                          (p) => setFilePathsForm((prev) => ({ ...prev, [row.key]: p })),
                                          `edit_${row.key}`
                                        )
                                      }
                                    >
                                      <FolderOpen className="w-3.5 h-3.5" />
                                    </Button>
                                  </div>
                                </div>
                              ))}
                            </div>
                            <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
                              <span className="text-[11px] text-[var(--text-muted)]">
                                Tek dosyalı modellerde Shard 2 / opsiyonel alanlar boş kalabilir; yalnızca JSON profili güncellenir.
                              </span>
                              <Button
                                size="sm"
                                variant="primary"
                                className="!h-8 !rounded-full !px-3.5 shrink-0"
                                disabled={filesBusy}
                                onClick={() => saveProfileFilePaths(activeStrataModel, sc)}
                              >
                                <Save className="w-3.5 h-3.5" />
                                {filesBusy ? "Kaydediliyor…" : "Yolları Kaydet"}
                              </Button>
                            </div>
                          </div>
                        ) : sc?.files && Object.keys(sc.files).length > 0 ? (
                          <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)] divide-y divide-[var(--border-subtle)]">
                            {Object.entries(sc.files).map(([roleKey, fpath]) => {
                              const rm = ROLE_META[roleKey] || { label: roleKey, tone: "neutral" };
                              return (
                                <div key={roleKey} className="px-3 py-1.5 flex items-center justify-between gap-3 text-[11.5px]">
                                  <Badge tone={rm.tone}>{rm.label}</Badge>
                                  <span className="font-mono text-[var(--text-secondary)] truncate" title={String(fpath)}>
                                    {String(fpath)}
                                  </span>
                                </div>
                              );
                            })}
                          </div>
                        ) : (
                          <div className="text-[11.5px] text-[var(--text-muted)]">
                            Henüz ek dosya yolu tanımlı değil.
                          </div>
                        )}
                      </div>
                    )}

                    <div className="px-5 py-4 space-y-2">
                      <div className="flex items-center gap-1.5 text-[12px] font-medium text-[var(--text-secondary)]">
                        <Terminal className="w-3.5 h-3.5" />
                        Çalıştırma Bayrakları Önizlemesi
                      </div>
                      <pre className="p-3 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] text-[11.5px] font-mono text-[var(--text-secondary)] whitespace-pre-wrap break-all leading-relaxed">
                        {commandPreview}
                      </pre>
                    </div>
                  </>
                )}
              </div>

              {/* Alt Aksiyon Çubuğu (Değişiklik Takibi) — Ekranın altında sabit */}
              <div className="sticky -bottom-4 z-20 px-5 min-h-[56px] py-2.5 rounded-b-2xl border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)]/95 backdrop-blur-md shadow-[0_-8px_24px_rgba(0,0,0,0.32)] flex flex-wrap items-center justify-between gap-3 shrink-0">
                <div className="flex items-center gap-2 min-w-0">
                  {isDirty ? (
                    <>
                      <StatusDot state="warn" className="w-2 h-2" />
                      <span className="text-[12.5px] font-medium text-[var(--text-primary)] truncate">
                        Kaydedilmemiş değişiklikler var
                      </span>
                    </>
                  ) : (
                    <>
                      <StatusDot
                        state={isSelectedRunning ? "on" : isSelectedStarting ? "warn" : "off"}
                        pulse={isSelectedRunning || isSelectedStarting}
                        className="w-2 h-2"
                      />
                      <span className="text-[12px] text-[var(--text-muted)] truncate">
                        {isSelectedRunning
                          ? `Bu model çalışıyor · :${strataPort}`
                          : isSelectedStarting
                            ? `Bu model yükleniyor… · :${strataPort}`
                            : hasProfile
                              ? `Seçili profil hazır · :${strataPort}`
                              : "Profil bekleniyor"}
                      </span>
                    </>
                  )}
                </div>

                <div className="flex items-center gap-2 shrink-0">
                  {isDirty && (
                    <Button
                      size="sm"
                      variant="ghost"
                      className="!h-9 !rounded-xl"
                      disabled={isBusy("saveModel")}
                      onClick={() => selectModelForEdit(activeStrataModel)}
                    >
                      <Undo2 className="w-3.5 h-3.5" />
                      Geri Al
                    </Button>
                  )}
                  <Button
                    size="sm"
                    variant="secondary"
                    className="!h-9 !rounded-xl"
                    disabled={isBusy("saveModel") || !hasProfile}
                    onClick={() => saveModelConfig(false, { restartStrata: false })}
                  >
                    <Save className="w-3.5 h-3.5" />
                    Kaydet
                  </Button>
                  <Button
                    size="sm"
                    variant="primary"
                    className="!h-9 !rounded-xl"
                    disabled={isBusy("saveModel") || !hasProfile}
                    onClick={() => saveModelConfig(true, { restartStrata: true })}
                  >
                    <Play className="w-3.5 h-3.5 fill-current" />
                    {strataUp
                      ? isSelectedRunning
                        ? "Kaydet & Motoru Yenile"
                        : "Kaydet & Bu Modele Geç"
                      : "Kaydet & Motoru Başlat"}
                  </Button>
                </div>
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
