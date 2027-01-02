// 3B sahne: model yükleme, ışık, kamera ve çizim. Dil modeli aynı ekran kartında çalıştığı için kare yalnız bir şey
// değişince çizilir; sahne kapatılınca doku, geometri ve çizim bağlamı geri verilir.
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { RoomEnvironment } from "three/examples/jsm/environments/RoomEnvironment.js";
import { niceTicks } from "../../utils/chat/chart.js";
import { checkFbx, checkGltf } from "../../utils/engine/modelCheck.js";
import { checkZip } from "../../utils/files/unzip.js";

const MAX_3MF = 150 * 1024 * 1024; // içindeki model XML'i

const plain = () => new THREE.MeshStandardMaterial({ color: 0x98a3b3, metalness: 0.1, roughness: 0.5, side: THREE.DoubleSide });

/** Dosyayı okur: `{ root, clips, unit }`. `part(ad)` modelin yanındaki dosyanın adresini verir. */
export async function readModel(data, ext, part, onMissing = () => {}) {
  const manager = new THREE.LoadingManager();
  // Model dosyası yalnız kendi yanındaki dosyaları isteyebilir; internete ya da başka uca gidemez.
  manager.setURLModifier((url) => (/^(data|blob):/i.test(url) ? url : /^[a-z][a-z0-9+.-]+:\/\//i.test(url) && !/^file:/i.test(url) ? "data:," : part(safeDecode(url.replace(/^\.\//, "")))));
  manager.onError = (url) => onMissing(url);
  const group = new THREE.Group();
  if (ext === "glb" || ext === "gltf") {
    checkGltf(data);
    const [{ GLTFLoader }, { MeshoptDecoder }] = await Promise.all([import("three/examples/jsm/loaders/GLTFLoader.js"), import("three/examples/jsm/libs/meshopt_decoder.module.js")]);
    const loader = new GLTFLoader(manager).setMeshoptDecoder(MeshoptDecoder).register((parser) => insideFiles(parser, manager));
    const draco = await dracoFor(data, manager);
    if (draco) loader.setDRACOLoader(draco);
    try {
      const gltf = await loader.parseAsync(data, "");
      return { root: gltf.scene || gltf.scenes[0], clips: gltf.animations || [], unit: "m" };
    } finally {
      draco?.dispose();
    }
  }
  if (ext === "fbx") {
    checkFbx(data);
    const { FBXLoader } = await import("three/examples/jsm/loaders/FBXLoader.js");
    const root = new FBXLoader(manager).parse(data, "");
    return { root, clips: root.animations || [], unit: "" };
  }
  if (ext === "obj") {
    const { OBJLoader } = await import("three/examples/jsm/loaders/OBJLoader.js");
    const text = new TextDecoder().decode(data);
    const loader = new OBJLoader(manager);
    const lib = /^mtllib\s+(.+)$/m.exec(text)?.[1].trim();
    if (lib) {
      const { MTLLoader } = await import("three/examples/jsm/loaders/MTLLoader.js");
      await fetch(part(lib)).then((r) => (r.ok ? r.text() : Promise.reject())).then((mtl) => loader.setMaterials(new MTLLoader(manager).parse(mtl, ""))).catch(() => onMissing(lib));
    }
    const root = loader.parse(text);
    dropBroken(root);
    if (!lib) root.traverse((o) => o.isMesh && (o.material = plain()));
    return { root, clips: [], unit: "" };
  }
  if (ext === "stl" || ext === "ply") {
    const geometry = ext === "stl"
      ? new (await import("three/examples/jsm/loaders/STLLoader.js")).STLLoader(manager).parse(data)
      : new (await import("three/examples/jsm/loaders/PLYLoader.js")).PLYLoader(manager).parse(data);
    const colored = Boolean(geometry.attributes.color);
    if (ext === "ply" && !geometry.index) {
      geometry.computeBoundingSphere();
      group.add(new THREE.Points(geometry, new THREE.PointsMaterial({ size: 2, sizeAttenuation: false, vertexColors: colored, color: colored ? 0xffffff : 0xb9c2cf })));
    } else {
      if (!geometry.attributes.normal) geometry.computeVertexNormals();
      const material = plain();
      if (colored) Object.assign(material, { vertexColors: true, color: new THREE.Color(0xffffff) });
      group.add(new THREE.Mesh(geometry, material));
    }
    // Bu biçimlerde yukarı yön çoğunlukla Z'dir.
    group.rotation.x = -Math.PI / 2;
    return { root: group, clips: [], unit: "" };
  }
  if (ext === "3mf") {
    await checkZip(data, { xml: MAX_3MF });
    const { ThreeMFLoader } = await import("three/examples/jsm/loaders/3MFLoader.js");
    group.add(new ThreeMFLoader(manager).parse(data));
    group.rotation.x = -Math.PI / 2;
    return { root: group, clips: [], unit: "mm" };
  }
  throw new Error(`.${ext} biçimi burada açılamıyor.`);
}

/** İçerik politikası `fetch`'in data: ve blob: adreslerini açmasına izin vermez; gömülü doku ve veri başka yoldan okunur. */
function insideFiles(parser, manager) {
  parser.textureLoader = new THREE.TextureLoader(manager);
  const files = parser.fileLoader;
  const far = files.load.bind(files);
  files.load = (url, onLoad, onProgress, onError) => {
    const inside = /^data:[^,]*;base64,(.*)$/s.exec(url);
    if (!inside) return far(url, onLoad, onProgress, onError);
    try {
      onLoad(Uint8Array.from(atob(inside[1]), (c) => c.charCodeAt(0)).buffer);
    } catch (e) {
      onError(e);
    }
    return undefined;
  };
  return { name: "MINUS_INSIDE_FILES" };
}

const safeDecode = (s) => {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
};

/** Draco ile sıkıştırılmış modelin çözücüsü; yalnız gerekiyorsa iner. Çalıştığı betik uygulamanın kendi dosyasıdır. */
async function dracoFor(data, manager) {
  const head = new TextDecoder("latin1").decode(typeof data === "string" ? new TextEncoder().encode(data.slice(0, 4e6)) : new Uint8Array(data, 0, Math.min(data.byteLength, 4e6)));
  if (!head.includes("KHR_draco_mesh_compression")) return null;
  const { DRACOLoader } = await import("three/examples/jsm/loaders/DRACOLoader.js");
  const loader = new DRACOLoader(manager);
  loader._initDecoder = function init() {
    this.decoderPending ??= fetch(`${__DRACO__}/draco_decoder.wasm`).then((r) => r.arrayBuffer()).then((wasm) => {
      this.decoderConfig.wasmBinary = wasm;
      this.workerSourceURL = `${__DRACO__}/worker.js`;
    });
    return this.decoderPending;
  };
  return loader;
}

/** Olmayan noktaya bağlı ya da sayı olmayan yüzeyleri atar; tek bozuk yüzey bütün ölçüyü ve kamerayı bozar. */
function dropBroken(root) {
  root.traverse((o) => {
    const position = o.geometry?.attributes.position;
    if (!position || position.array.every(Number.isFinite)) return;
    const step = o.isMesh ? 3 : o.isLineSegments ? 2 : 1;
    const keep = [];
    for (let i = 0; i + step <= position.count; i += step) {
      if (position.array.subarray(i * 3, (i + step) * 3).every(Number.isFinite)) for (let k = 0; k < step; k += 1) keep.push(i + k);
    }
    o.geometry.setIndex(keep);
    const clean = o.geometry.toNonIndexed();
    o.geometry.dispose();
    o.geometry = clean;
  });
}

export function dispose(root) {
  root?.traverse((o) => {
    o.geometry?.dispose();
    o.skeleton?.dispose?.();
    for (const m of [o.material].flat()) {
      if (!m) continue;
      for (const v of Object.values(m)) {
        if (!v?.isTexture) continue;
        v.source?.data?.close?.(); // ImageBitmap çöp toplayıcıyı beklemesin
        v.dispose();
      }
      m.dispose();
    }
  });
}

/** Modelin ölçüleri ve sayıları. */
export function measure(root) {
  root.updateMatrixWorld(true);
  const box = new THREE.Box3().setFromObject(root, true);
  let triangles = 0;
  let points = 0;
  root.traverse((o) => {
    const g = o.geometry;
    if (!g) return;
    const n = (g.index?.count ?? g.attributes.position?.count ?? 0) * (o.isInstancedMesh ? o.count : 1);
    if (o.isPoints) points += n;
    else if (o.isMesh) triangles += Math.round(n / 3);
  });
  return { box, triangles, points, size: box.isEmpty() ? null : box.getSize(new THREE.Vector3()) };
}

/** Işık, zemin ve gölge. `radius` modelin büyüklüğüdür; her şey ona göre ölçeklenir. */
export function buildStage(scene, box, { dark = true } = {}) {
  const sphere = box.getBoundingSphere(new THREE.Sphere());
  const r = Math.max(sphere.radius, 1e-6);
  const key = new THREE.DirectionalLight(0xffffff, 1.7);
  key.position.copy(sphere.center).add(new THREE.Vector3(1.1, 2.2, 1.5).multiplyScalar(r * 1.6));
  key.target.position.copy(sphere.center);
  key.castShadow = true;
  key.shadow.mapSize.set(1024, 1024);
  key.shadow.radius = 5;
  key.shadow.normalBias = r * 0.01;
  Object.assign(key.shadow.camera, { left: -r * 1.6, right: r * 1.6, top: r * 1.6, bottom: -r * 1.6, near: r * 0.1, far: r * 9 });
  const fill = new THREE.DirectionalLight(0xbcd2ff, 0.5);
  fill.position.copy(sphere.center).add(new THREE.Vector3(-2, 0.8, -1.4).multiplyScalar(r));
  fill.target = key.target;
  const ground = new THREE.Mesh(new THREE.PlaneGeometry(r * 14, r * 14), new THREE.ShadowMaterial({ opacity: dark ? 0.42 : 0.2, depthWrite: false }));
  ground.rotation.x = -Math.PI / 2;
  ground.position.set(sphere.center.x, box.min.y - r * 0.002, sphere.center.z);
  ground.receiveShadow = true;
  const step = niceTicks(0, r * 2, 6)[1];
  const grid = new THREE.GridHelper(step * 16, 16, dark ? 0x3d4350 : 0xb9b8b0, dark ? 0x23262e : 0xd9d8d1);
  grid.position.set(sphere.center.x, box.min.y - r * 0.003, sphere.center.z);
  grid.material.transparent = true;
  grid.material.opacity = 0.75;
  scene.add(key, key.target, fill, ground, grid);
  return { sphere, grid, ground, step };
}

/** Modeli, pencere oranı ne olursa olsun bütünüyle görecek kamera yeri. */
export function frame(camera, sphere, dir = new THREE.Vector3(0.95, 0.55, 1.25)) {
  const r = Math.max(sphere.radius, 1e-6);
  const half = THREE.MathUtils.degToRad(camera.fov / 2);
  const dist = (r / Math.sin(Math.min(half, Math.atan(Math.tan(half) * camera.aspect)))) * 1.02;
  camera.position.copy(sphere.center).addScaledVector(dir.clone().normalize(), dist);
  camera.near = dist / 200;
  camera.far = dist + r * 30;
  camera.lookAt(sphere.center);
  camera.updateProjectionMatrix();
}

/** OBJ ve FBX'in eski malzemesi çevre ışığını almaz, gölgede simsiyah kalır; aynı renk ve dokularla yenisine çevrilir. */
function modern(old, seen) {
  if (!old?.isMeshPhongMaterial && !old?.isMeshLambertMaterial) return old;
  if (seen.has(old)) return seen.get(old);
  const m = new THREE.MeshStandardMaterial({ metalness: 0.05, roughness: old.shininess ? Math.min(0.95, Math.max(0.2, Math.sqrt(2 / (old.shininess + 2)) * 1.6)) : 0.85 });
  for (const k of ["name", "map", "normalMap", "bumpMap", "bumpScale", "emissiveMap", "emissiveIntensity", "alphaMap", "aoMap", "displacementMap", "displacementScale", "transparent", "opacity", "alphaTest", "side", "vertexColors", "flatShading", "depthWrite", "wireframe"]) if (old[k] !== undefined) m[k] = old[k];
  m.color.copy(old.color);
  m.emissive.copy(old.emissive);
  if (old.normalScale) m.normalScale.copy(old.normalScale);
  old.dispose();
  seen.set(old, m);
  return m;
}

export function prepareModel(root, { shadows = true } = {}) {
  const seen = new Map();
  root.traverse((o) => {
    if (!o.isMesh) return;
    if (!o.material) o.material = plain();
    o.material = Array.isArray(o.material) ? o.material.map((m) => modern(m, seen)) : modern(o.material, seen);
    if (!o.geometry.attributes.normal) o.geometry.computeVertexNormals();
    o.castShadow = shadows;
    o.receiveShadow = shadows;
  });
}

/** Hareket sırasında çözünürlük: ekran kartı yetişemiyorsa (ağır model, arkada çalışan başka iş) kademe kademe iner,
 * hareket bitince tam çözünürlük döner. Kare aralıkları ms. */
export function framePace(full) {
  const steps = [1, 0.75, 0.5];
  let step = 0;
  let slow = 0;
  let fast = 0;
  return {
    full,
    moving(gap) {
      if (gap > 200) return full * steps[step]; // ilk kare ya da arka plandan dönüş
      slow = gap > 34 ? slow + 1 : 0;
      fast = gap > 0 && gap < 20 ? fast + 1 : 0;
      if (slow >= 4 && step < steps.length - 1) {
        step += 1;
        slow = 0;
      } else if (fast >= 90 && step > 0) {
        step -= 1;
        fast = 0;
      }
      return full * steps[step];
    },
  };
}

/** Ekrandaki görüntüleyici. Aynı anda bir kare çizer; `draw()` istenmeden ekran kartı çalışmaz. */
export function createViewer(host, { dark, onLost }) {
  const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true, powerPreference: "low-power" });
  renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
  renderer.toneMapping = THREE.NeutralToneMapping;
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = THREE.VSMShadowMap;
  renderer.shadowMap.autoUpdate = false;
  host.replaceChildren(renderer.domElement);
  const scene = new THREE.Scene();
  const pmrem = new THREE.PMREMGenerator(renderer);
  const room = new RoomEnvironment();
  const env = pmrem.fromScene(room, 0.04);
  room.dispose();
  pmrem.dispose();
  scene.environment = env.texture;
  scene.environmentIntensity = 0.75;
  const camera = new THREE.PerspectiveCamera(38, 1, 0.01, 100);
  const controls = new OrbitControls(camera, renderer.domElement);
  controls.enableDamping = true;
  controls.dampingFactor = 0.09;
  controls.autoRotateSpeed = 1.4;
  const clock = new THREE.Clock(false);
  let model = null;
  let stage = null;
  let mixer = null;
  let action = null;
  let clips = [];
  let playing = false;
  let visible = true;
  let raf = 0;
  let settle = 0;
  let dead = false;

  const pace = framePace(Math.min(window.devicePixelRatio || 1, 2));
  const sharpen = (ratio) => {
    if (ratio !== renderer.getPixelRatio()) renderer.setPixelRatio(ratio);
  };
  const live = () => visible && !document.hidden && (controls.autoRotate || (mixer && playing));
  // `raf` kare çizilirken dolu kalır: `controls.update()` "change" yayınca `draw()` ikinci bir döngü başlatmasın.
  const loop = () => {
    if (dead || !visible || document.hidden) {
      raf = 0;
      return;
    }
    const gap = clock.getDelta();
    const dt = Math.min(gap, 0.1);
    sharpen(pace.moving(gap * 1000));
    if (mixer && playing) {
      mixer.update(dt);
      renderer.shadowMap.needsUpdate = true;
    }
    if (controls.update(dt)) settle = 2;
    renderer.render(scene, camera);
    if (live() || settle > 0) {
      settle -= 1;
      raf = requestAnimationFrame(loop);
      return;
    }
    raf = 0;
    clock.stop();
    if (pace.full !== renderer.getPixelRatio()) {
      sharpen(pace.full);
      renderer.render(scene, camera);
    }
  };
  const draw = () => {
    if (raf || dead) return;
    if (!clock.running) clock.start();
    raf = requestAnimationFrame(loop);
  };
  controls.addEventListener("change", draw);
  const onVisible = () => draw();
  document.addEventListener("visibilitychange", onVisible);
  const canvas = renderer.domElement;
  const lost = (e) => {
    e.preventDefault();
    if (!dead) onLost();
  };
  canvas.addEventListener("webglcontextlost", lost);

  return {
    canvas,
    show({ root, clips: list }) {
      prepareModel(root);
      model = root;
      clips = list;
      scene.add(root);
      const m = measure(root);
      if (!m.size) throw new Error("Modelde görünecek bir şey yok.");
      if (![m.size.x, m.size.y, m.size.z].every(Number.isFinite)) throw new Error("Model dosyası bozuk: noktaların yeri okunamıyor.");
      stage = buildStage(scene, m.box, { dark });
      frame(camera, stage.sphere);
      controls.target.copy(stage.sphere.center);
      controls.minDistance = stage.sphere.radius * 0.05;
      controls.maxDistance = stage.sphere.radius * 20;
      controls.update();
      controls.saveState();
      if (clips.length) {
        mixer = new THREE.AnimationMixer(root);
        this.clip(0);
      }
      renderer.shadowMap.needsUpdate = true;
      draw();
      return m;
    },
    clip(i) {
      const next = mixer.clipAction(clips[i]).reset().play();
      if (action && action !== next) action.stop();
      action = next;
      draw();
    },
    play(on) {
      playing = on;
      draw();
    },
    rotate(on) {
      controls.autoRotate = on;
      draw();
    },
    wire(on) {
      model?.traverse((o) => {
        for (const mat of [o.material].flat()) if (mat && "wireframe" in mat) mat.wireframe = on;
      });
      draw();
    },
    grid(on) {
      if (stage) stage.grid.visible = on;
      draw();
    },
    reset() {
      frame(camera, stage.sphere);
      controls.target.copy(stage.sphere.center);
      controls.update();
      draw();
    },
    turn(dx, dy) {
      const offset = camera.position.clone().sub(controls.target);
      const s = new THREE.Spherical().setFromVector3(offset);
      s.theta -= dx;
      s.phi = Math.min(Math.PI - 0.05, Math.max(0.05, s.phi - dy));
      camera.position.copy(controls.target).add(offset.setFromSpherical(s));
      controls.update();
      draw();
    },
    zoom(k) {
      camera.position.sub(controls.target).multiplyScalar(k).add(controls.target);
      controls.update();
      draw();
    },
    visible(on) {
      visible = on;
      if (on) draw();
    },
    resize(w, h) {
      if (w < 2 || h < 2) return;
      camera.aspect = w / h;
      camera.updateProjectionMatrix();
      renderer.setSize(w, h, false);
      draw();
    },
    /** Şu anki kare; `transparent` değilse verilen zemin rengiyle. */
    picture(background) {
      renderer.render(scene, camera);
      if (!background) return canvas.toDataURL("image/png");
      const out = document.createElement("canvas");
      out.width = canvas.width;
      out.height = canvas.height;
      const ctx = out.getContext("2d");
      ctx.fillStyle = background;
      ctx.fillRect(0, 0, out.width, out.height);
      ctx.drawImage(canvas, 0, 0);
      return out.toDataURL("image/png");
    },
    close() {
      dead = true;
      cancelAnimationFrame(raf);
      document.removeEventListener("visibilitychange", onVisible);
      canvas.removeEventListener("webglcontextlost", lost);
      mixer?.stopAllAction();
      mixer?.uncacheRoot(model);
      dispose(scene);
      env.dispose();
      controls.dispose();
      renderer.dispose();
      renderer.forceContextLoss();
      canvas.remove();
    },
  };
}
