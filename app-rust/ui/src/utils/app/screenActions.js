// Bilgisayar ve tarayıcı araçlarının adımları: [sürerken, bitince]. Sohbetteki satır da hep üstte duran canlı panel de bunu söyler.
const DESKTOP = {
  capture_screenshot: ["Ekrana bakılıyor", "Ekrana bakıldı"],
  get_window_tree: ["Pencere okunuyor", "Pencere okundu"],
  get_applications_and_windows_list: ["Açık pencerelere bakılıyor", "Açık pencerelere bakıldı"],
  open_application: ["Program açılıyor", "Program açıldı"],
  activate_element: ["Pencere öne getiriliyor", "Pencere öne getirildi"],
  click_element: ["Tıklanıyor", "Tıklandı"],
  invoke_element: ["Tıklanıyor", "Tıklandı"],
  double_click: ["Çift tıklanıyor", "Çift tıklandı"],
  right_click: ["Sağ tıklanıyor", "Sağ tıklandı"],
  type_into_element: ["Yazılıyor", "Yazıldı"],
  set_value: ["Yazılıyor", "Yazıldı"],
  press_key: ["Tuşa basılıyor", "Tuşa basıldı"],
  press_key_global: ["Tuşa basılıyor", "Tuşa basıldı"],
  scroll_element: ["Kaydırılıyor", "Kaydırıldı"],
  mouse_drag: ["Sürükleniyor", "Sürüklendi"],
  wait_for_element: ["Ekran bekleniyor", "Ekran beklendi"],
  validate_element: ["Ekran denetleniyor", "Ekran denetlendi"],
  wait_for_change: ["Ekran bekleniyor", "Ekran beklendi"],
  delay: ["Ekran bekleniyor", "Ekran beklendi"],
  execute_sequence: ["Adımlar yapılıyor", "Adımlar yapıldı"],
};

const BROWSER = {
  browser_navigate: ["Sayfa açılıyor", "Sayfa açıldı"],
  browser_navigate_back: ["Geri dönülüyor", "Geri dönüldü"],
  browser_snapshot: ["Sayfa okunuyor", "Sayfa okundu"],
  browser_find: ["Sayfada aranıyor", "Sayfada arandı"],
  browser_click: ["Sayfada tıklanıyor", "Sayfada tıklandı"],
  browser_mouse_click_xy: ["Sayfada tıklanıyor", "Sayfada tıklandı"],
  browser_type: ["Sayfaya yazılıyor", "Sayfaya yazıldı"],
  browser_fill_form: ["Form dolduruluyor", "Form dolduruldu"],
  browser_select_option: ["Seçim yapılıyor", "Seçim yapıldı"],
  browser_press_key: ["Tuşa basılıyor", "Tuşa basıldı"],
  browser_wait_for: ["Sayfa bekleniyor", "Sayfa beklendi"],
  browser_take_screenshot: ["Sayfanın görüntüsüne bakılıyor", "Sayfanın görüntüsüne bakıldı"],
  browser_mouse_wheel: ["Sayfa kaydırılıyor", "Sayfa kaydırıldı"],
  browser_close: ["Tarayıcı kapatılıyor", "Tarayıcı kapatıldı"],
};

const TABLES = { desktop_control: DESKTOP, browser_control: BROWSER };
const quoted = (v) => (v ? `"${v}"` : "");
/** "Button|Kaydet" ya da "role:Button >> name:Kaydet" seçicisinde kişinin gördüğü ad. */
const labelOf = (selector) => String(selector || "").split(">>").pop().replace(/^\s*(name|text|role):/i, "").split("|").pop().trim();

/** Adımın neye yapıldığı. Koordinat kişiye bir şey söylemez; onun yerine sonuçta adı geçen pencere yazılır. */
function targetOf(step, args, result) {
  if (step === "open_application") return args.app_name || args.name || args.path || "";
  if (/^press_key|^browser_press_key$/.test(step)) return args.key || args.keys || "";
  if (/^(type_into_element|set_value|browser_type)$/.test(step)) return quoted(args.text ?? args.text_to_type ?? args.value);
  if (step === "execute_sequence") {
    const steps = [args.steps, args.items, args.actions].find(Array.isArray) || [];
    return steps.map((s) => {
      const name = s?.tool || s?.tool_name || s?.name;
      const inner = s?.args || s?.arguments || s || {};
      return [DESKTOP[name]?.[1] || name, targetOf(name, inner, "")].filter(Boolean).join(" ");
    }).join(", ");
  }
  const window = String(result || "").slice(0, 400).match(/"([^"\n]+)" penceresi/)?.[1] || "";
  return labelOf(args.selector) || args.element || args.title || args.process || args.url || args.text || window;
}

/** Bilgisayar ya da tarayıcı adımıysa sözü ve hedefi, değilse `null`. */
export function screenAction(name, args, result) {
  const table = TABLES[name];
  const step = String(args?.tool || "");
  if (!table || !step) return null;
  const inner = args.args && typeof args.args === "object" ? args.args : {};
  return { verbs: table[step] || null, target: String(targetOf(step, inner, result) || "") };
}
