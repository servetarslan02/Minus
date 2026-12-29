import React, { useEffect, useRef, useState } from "react";
import {
  Box, Camera, ExternalLink, FolderOpen, Grid3X3, Maximize2, Minimize2,
  Pause, Play, RefreshCw, RotateCcw,
} from "lucide-react";
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { FBXLoader } from "three/examples/jsm/loaders/FBXLoader.js";
import { OBJLoader } from "three/examples/jsm/loaders/OBJLoader.js";
import { STLLoader } from "three/examples/jsm/loaders/STLLoader.js";
import { getAuthHeaders } from "../api.js";

function disposeObjectTree(root) {
  if (!root) return;
  root.traverse((obj) => {
    if (obj.geometry) obj.geometry.dispose();
    const mats = Array.isArray(obj.material) ? obj.material : obj.material ? [obj.material] : [];
    for (const mat of mats) {
      for (const key of ["map", "normalMap", "roughnessMap", "metalnessMap", "emissiveMap", "aoMap", "alphaMap", "envMap"]) {
        if (mat[key] && typeof mat[key].dispose === "function") mat[key].dispose();
      }
      if (typeof mat.dispose === "function") mat.dispose();
    }
  });
}

function normalizeObjectToOrigin(object) {
  const box = new THREE.Box3().setFromObject(object);
  if (box.isEmpty()) return;
  const size = box.getSize(new THREE.Vector3());
  const center = box.getCenter(new THREE.Vector3());
  const maxDim = Math.max(size.x, size.y, size.z, 0.001);
  const scale = 2.4 / maxDim;
  object.scale.multiplyScalar(scale);
  object.position.sub(center.multiplyScalar(scale));

  const box2 = new THREE.Box3().setFromObject(object);
  object.position.y -= box2.min.y;
}

function frameCameraOnObject(camera, controls, object) {
  const box = new THREE.Box3().setFromObject(object);
  if (box.isEmpty()) return;
  const c = box.getCenter(new THREE.Vector3());
  controls.target.copy(c);
  camera.position.set(c.x + 2.8, c.y + 1.9, c.z + 3.2);
  camera.near = 0.01;
  camera.far = 200;
  camera.updateProjectionMatrix();
  controls.update();
}

export default function Model3DViewer({
  mediaUrl,
  rawPath = "",
  fileName = "model",
  ext = "glb",
  fullHeight = false,
  onOpenInBrowser,
}) {
  const mountRef = useRef(null);
  const rendererRef = useRef(null);
  const controlsRef = useRef(null);
  const cameraRef = useRef(null);
  const rootObjRef = useRef(null);
  const mixerRef = useRef(null);
  const animClipsRef = useRef([]);
  const activeActionRef = useRef(null);
  const animPlayingRef = useRef(true);

  const [loading, setLoading] = useState(true);
  const [err, setErr] = useState("");
  const [autoRotate, setAutoRotate] = useState(true);
  const [wireframe, setWireframe] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [stats, setStats] = useState({ meshes: 0, tris: 0 });
  const [animNames, setAnimNames] = useState([]);
  const [selectedAnim, setSelectedAnim] = useState(0);
  const [animPlaying, setAnimPlaying] = useState(true);
  const [snapOk, setSnapOk] = useState(false);

  useEffect(() => {
    animPlayingRef.current = animPlaying;
  }, [animPlaying]);

  useEffect(() => {
    if (controlsRef.current) {
      controlsRef.current.autoRotate = autoRotate;
    }
  }, [autoRotate]);

  useEffect(() => {
    if (!rootObjRef.current) return;
    rootObjRef.current.traverse((child) => {
      if (child.isMesh && child.material) {
        const mats = Array.isArray(child.material) ? child.material : [child.material];
        for (const m of mats) {
          if ("wireframe" in m) m.wireframe = wireframe;
        }
      }
    });
  }, [wireframe]);

  useEffect(() => {
    const mixer = mixerRef.current;
    const clips = animClipsRef.current;
    if (!mixer || !clips || clips.length === 0) return;
    const clip = clips[selectedAnim] || clips[0];
    if (!clip) return;
    if (activeActionRef.current) activeActionRef.current.stop();
    const action = mixer.clipAction(clip);
    action.reset().play();
    activeActionRef.current = action;
  }, [selectedAnim, animNames]);

  useEffect(() => {
    const container = mountRef.current;
    if (!container || !mediaUrl) return;
    let disposed = false;
    let rafId = 0;

    setLoading(true);
    setErr("");
    setAnimNames([]);
    setSelectedAnim(0);

    const width = Math.max(container.clientWidth || 480, 260);
    const height = Math.max(container.clientHeight || (fullHeight ? 600 : 320), 220);

    let renderer;
    try {
      renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: true });
      renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
      renderer.setSize(width, height);
      renderer.toneMapping = THREE.ACESFilmicToneMapping;
      renderer.toneMappingExposure = 1.1;
      container.innerHTML = "";
      container.appendChild(renderer.domElement);
      rendererRef.current = renderer;
    } catch (e) {
      setErr(`WebGL başlatılamadı: ${e?.message || e}`);
      setLoading(false);
      return;
    }

    const scene = new THREE.Scene();
    const camera = new THREE.PerspectiveCamera(45, width / height, 0.01, 200);
    camera.position.set(2.8, 1.9, 3.2);
    cameraRef.current = camera;

    const controls = new OrbitControls(camera, renderer.domElement);
    controls.enableDamping = true;
    controls.dampingFactor = 0.06;
    controls.autoRotate = autoRotate;
    controls.autoRotateSpeed = 1.6;
    controlsRef.current = controls;

    scene.add(new THREE.HemisphereLight(0xdbeafe, 0x1e293b, 1.15));
    const keyLight = new THREE.DirectionalLight(0xffffff, 1.4);
    keyLight.position.set(4, 7, 5);
    scene.add(keyLight);
    const rimLight = new THREE.DirectionalLight(0x93c5fd, 0.65);
    rimLight.position.set(-5, 3, -4);
    scene.add(rimLight);

    const grid = new THREE.GridHelper(10, 20, 0x3b82f6, 0x1e293b);
    grid.material.opacity = 0.32;
    grid.material.transparent = true;
    scene.add(grid);

    const onLoaded = (obj, clips = []) => {
      if (disposed) {
        disposeObjectTree(obj);
        return;
      }
      let meshes = 0;
      let tris = 0;
      obj.traverse((child) => {
        if (child.isMesh) {
          meshes += 1;
          if (!child.material) {
            child.material = new THREE.MeshStandardMaterial({
              color: 0x60a5fa,
              metalness: 0.25,
              roughness: 0.45,
            });
          }
          const g = child.geometry;
          if (g) {
            if (!g.attributes.normal) g.computeVertexNormals();
            tris += g.index ? Math.round(g.index.count / 3) : Math.round((g.attributes.position?.count || 0) / 3);
          }
        }
      });
      rootObjRef.current = obj;
      scene.add(obj);
      normalizeObjectToOrigin(obj);
      frameCameraOnObject(camera, controls, obj);
      if (Array.isArray(clips) && clips.length > 0) {
        const mixer = new THREE.AnimationMixer(obj);
        mixerRef.current = mixer;
        animClipsRef.current = clips;
        const action = mixer.clipAction(clips[0]);
        action.play();
        activeActionRef.current = action;
        setAnimNames(clips.map((c, i) => c.name || `Animasyon ${i + 1}`));
      } else {
        mixerRef.current = null;
        animClipsRef.current = [];
        activeActionRef.current = null;
      }
      setStats({ meshes, tris });
      setLoading(false);
    };

    const onError = (e) => {
      if (disposed) return;
      setErr(`3B model yüklenemedi: ${e?.message || String(e || "Bilinmeyen hata")}`);
      setLoading(false);
    };

    const isLocalApi = String(mediaUrl || "").startsWith("/api/") ||
      (typeof window !== "undefined" && String(mediaUrl || "").startsWith(`${window.location.origin}/api/`));
    const authHeaders = isLocalApi ? getAuthHeaders() : null;
    const applyLoaderAuth = (loader) => {
      if (authHeaders && Object.keys(authHeaders).length > 0 && typeof loader.setRequestHeader === "function") {
        loader.setRequestHeader(authHeaders);
      }
      return loader;
    };
    const lowExt = String(ext || "").toLowerCase();
    if (lowExt === "glb" || lowExt === "gltf") {
      applyLoaderAuth(new GLTFLoader()).load(mediaUrl, (gltf) => onLoaded(gltf.scene, gltf.animations || []), undefined, onError);
    } else if (lowExt === "fbx") {
      applyLoaderAuth(new FBXLoader()).load(mediaUrl, (fbx) => onLoaded(fbx, fbx.animations || []), undefined, onError);
    } else if (lowExt === "obj") {
      applyLoaderAuth(new OBJLoader()).load(mediaUrl, (obj) => onLoaded(obj, []), undefined, onError);
    } else if (lowExt === "stl") {
      applyLoaderAuth(new STLLoader()).load(
        mediaUrl,
        (geom) => {
          const mat = new THREE.MeshStandardMaterial({
            color: 0x60a5fa,
            metalness: 0.22,
            roughness: 0.38,
          });
          const mesh = new THREE.Mesh(geom, mat);
          const group = new THREE.Group();
          group.add(mesh);
          onLoaded(group, []);
        },
        undefined,
        onError
      );
    } else {
      onError(new Error(`Desteklenmeyen 3B formatı: .${lowExt}`));
    }

    const ro = new ResizeObserver(() => {
      if (disposed || !container) return;
      const w = Math.max(container.clientWidth || 320, 200);
      const h = Math.max(container.clientHeight || 240, 200);
      camera.aspect = w / h;
      camera.updateProjectionMatrix();
      renderer.setSize(w, h);
    });
    ro.observe(container);

    const clock = new THREE.Clock();
    const animate = () => {
      if (disposed || document.hidden) {
        rafId = 0;
        return;
      }
      rafId = requestAnimationFrame(animate);
      const dt = clock.getDelta();
      if (mixerRef.current && animPlayingRef.current) {
        mixerRef.current.update(dt);
      }
      controls.update();
      renderer.render(scene, camera);
    };
    const onVisibility = () => {
      if (disposed) return;
      if (document.hidden) {
        if (rafId) { cancelAnimationFrame(rafId); rafId = 0; }
      } else if (!rafId) {
        clock.getDelta();
        animate();
      }
    };
    document.addEventListener("visibilitychange", onVisibility);
    animate();

    return () => {
      disposed = true;
      document.removeEventListener("visibilitychange", onVisibility);
      if (rafId) cancelAnimationFrame(rafId);
      ro.disconnect();
      try { mixerRef.current?.stopAllAction(); } catch {}
      try { disposeObjectTree(scene); } catch {}
      controls.dispose();
      renderer.dispose();
      try { renderer.forceContextLoss(); } catch {}
      try { container.innerHTML = ""; } catch {}
      rendererRef.current = null;
      mixerRef.current = null;
      animClipsRef.current = [];
      activeActionRef.current = null;
      rootObjRef.current = null;
    };
  }, [mediaUrl, ext]);

  const snapTimerRef = useRef(null);
  useEffect(() => () => clearTimeout(snapTimerRef.current), []);

  const handleReset = () => {
    if (cameraRef.current && controlsRef.current && rootObjRef.current) {
      frameCameraOnObject(cameraRef.current, controlsRef.current, rootObjRef.current);
    }
  };

  const handleSnapshotToChat = () => {
    const dom = rendererRef.current?.domElement;
    if (!dom) return;
    try {
      const dataUrl = dom.toDataURL("image/png");
      window.dispatchEvent(
        new CustomEvent("minus:attach-image", {
          detail: { dataUrl, name: `${fileName}_aci.png` },
        })
      );
      setSnapOk(true);
      clearTimeout(snapTimerRef.current);
      snapTimerRef.current = setTimeout(() => setSnapOk(false), 1800);
    } catch {}
  };

  const handleRevealInFolder = () => {
    if (!rawPath) return;
    fetch("/api/reveal-file", {
      method: "POST",
      headers: { "Content-Type": "application/json", ...getAuthHeaders() },
      body: JSON.stringify({ path: rawPath }),
    }).catch(() => {});
  };

  const wrapperClass = expanded
    ? "fixed inset-4 z-[110] flex flex-col rounded-2xl border border-[var(--border-strong)] bg-[#0b1020] shadow-2xl overflow-hidden"
    : fullHeight
    ? "w-full h-full flex flex-col bg-[#0b1020] overflow-hidden"
    : "my-3 w-full max-w-[680px] rounded-2xl border border-[var(--border-strong)] bg-[#0b1020]/95 shadow-lg overflow-hidden";

  return (
    <div className={wrapperClass} data-testid="model-3d-viewer">
      <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 border-b border-white/10 bg-white/[0.03] text-[11px]">
        <div className="flex items-center gap-2 min-w-0">
          <Box className="w-3.5 h-3.5 text-sky-400 shrink-0" />
          <span className="font-mono font-semibold text-sky-300 uppercase shrink-0">.{ext}</span>
          <span className="truncate text-slate-200 font-mono max-w-[160px]">{fileName}</span>
          {stats.tris > 0 && (
            <span className="text-[10px] text-slate-400 font-mono hidden sm:inline">
              {stats.meshes} mesh · {stats.tris.toLocaleString()} üçgen
            </span>
          )}
        </div>
        <div className="flex flex-wrap items-center gap-1 shrink-0">
          {animNames.length > 0 && (
            <div className="inline-flex items-center gap-1 mr-1">
              <button
                type="button"
                onClick={() => setAnimPlaying((v) => !v)}
                className="p-1 rounded-lg border border-white/10 bg-white/5 text-sky-300 hover:text-white cursor-pointer"
                title={animPlaying ? "Animasyonu duraklat" : "Animasyonu oynat"}
              >
                {animPlaying ? <Pause className="w-3 h-3" /> : <Play className="w-3 h-3" />}
              </button>
              <select
                value={selectedAnim}
                onChange={(e) => setSelectedAnim(Number(e.target.value))}
                className="h-6 px-1.5 rounded-lg border border-white/10 bg-[#0f172a] text-[10.5px] text-slate-200 font-mono"
                title="Animasyon seç"
              >
                {animNames.map((n, i) => (
                  <option key={i} value={i}>{n}</option>
                ))}
              </select>
            </div>
          )}
          <button
            type="button"
            onClick={handleSnapshotToChat}
            data-testid="model-3d-snap-btn"
            className={`px-2 py-1 rounded-lg border text-[10.5px] inline-flex items-center gap-1 cursor-pointer transition ${
              snapOk
                ? "border-emerald-500/50 bg-emerald-500/20 text-emerald-300"
                : "border-sky-500/35 bg-sky-500/15 text-sky-200 hover:bg-sky-500/25"
            }`}
            title="Bu açıdan fotoğraf çekip sohbete ekle"
          >
            <Camera className="w-3 h-3" /> {snapOk ? "Sohbete Eklendi ✓" : "Açıdan Çek"}
          </button>
          <button
            type="button"
            onClick={() => setAutoRotate((v) => !v)}
            className={`px-2 py-1 rounded-lg border text-[10.5px] inline-flex items-center gap-1 cursor-pointer transition ${
              autoRotate
                ? "border-sky-500/40 bg-sky-500/15 text-sky-300"
                : "border-white/10 bg-white/5 text-slate-300 hover:text-white"
            }`}
            title="Otomatik döndürme"
          >
            <RefreshCw className="w-3 h-3" /> Döndür
          </button>
          <button
            type="button"
            onClick={() => setWireframe((v) => !v)}
            className={`px-2 py-1 rounded-lg border text-[10.5px] inline-flex items-center gap-1 cursor-pointer transition ${
              wireframe
                ? "border-amber-500/40 bg-amber-500/15 text-amber-300"
                : "border-white/10 bg-white/5 text-slate-300 hover:text-white"
            }`}
            title="Tel kafes görünümü"
          >
            <Grid3X3 className="w-3 h-3" /> Tel
          </button>
          <button
            type="button"
            onClick={handleReset}
            className="p-1.5 rounded-lg border border-white/10 bg-white/5 text-slate-300 hover:text-white cursor-pointer"
            title="Kamerayı sıfırla"
          >
            <RotateCcw className="w-3 h-3" />
          </button>
          {rawPath && (
            <button
              type="button"
              onClick={handleRevealInFolder}
              className="p-1.5 rounded-lg border border-white/10 bg-white/5 text-slate-300 hover:text-white cursor-pointer"
              title="Klasörde göster"
            >
              <FolderOpen className="w-3 h-3" />
            </button>
          )}
          {onOpenInBrowser && !fullHeight && (
            <button
              type="button"
              onClick={onOpenInBrowser}
              className="px-2 py-1 rounded-lg border border-white/10 bg-white/5 text-slate-300 hover:text-white inline-flex items-center gap-1 cursor-pointer"
              title="Sağdaki tarayıcıda aç"
            >
              <ExternalLink className="w-3 h-3" /> Tarayıcı
            </button>
          )}
          {!fullHeight && (
            <button
              type="button"
              onClick={() => setExpanded((v) => !v)}
              className="p-1.5 rounded-lg border border-white/10 bg-white/5 text-slate-300 hover:text-white cursor-pointer"
              title={expanded ? "Küçült" : "Tam ekran"}
            >
              {expanded ? <Minimize2 className="w-3 h-3" /> : <Maximize2 className="w-3 h-3" />}
            </button>
          )}
        </div>
      </div>

      <div
        className={`relative w-full ${
          expanded || fullHeight ? "flex-1 min-h-[380px]" : "h-[320px]"
        } bg-[radial-gradient(circle_at_50%_35%,rgba(56,189,248,0.12),rgba(11,16,32,0.98))]`}
      >
        <div ref={mountRef} className="w-full h-full cursor-grab active:cursor-grabbing" />
        {loading && (
          <div className="absolute inset-0 flex items-center justify-center bg-[#0b1020]/70 text-xs text-sky-300 font-mono">
            3B model yükleniyor…
          </div>
        )}
        {err && (
          <div className="absolute inset-0 flex items-center justify-center p-4 bg-[#0b1020]/90 text-xs text-red-300 font-mono text-center">
            {err}
          </div>
        )}
        {!loading && !err && (
          <div className="pointer-events-none absolute bottom-2 left-3 text-[10px] font-mono text-white/45">
            Sol tık: Döndür · Sağ tık: Kaydır · Tekerlek: Yakınlaştır
          </div>
        )}
      </div>
    </div>
  );
}
