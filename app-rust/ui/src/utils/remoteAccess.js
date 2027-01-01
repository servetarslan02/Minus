/** Uzaktan erişimin adresi ve anahtarı taşıyan bağlantı. */
const KEY_NAME = "minus_api_key";

/** Dışarıdan ulaşılan adres: önce internet tüneli, sonra açık olan yerel ağ. */
export function reachableAddress(config, tunnel) {
  if (!config?.enabled) return "";
  return tunnel || (config.active_bind_lan && config.lan_address) || "";
}

/** Anahtar `#` bölümünde durur: tarayıcı bu bölümü sunucuya da tünele de göndermez. */
export function connectLink(address, key) {
  return `${address}/#key=${encodeURIComponent(key)}`;
}

/** Karekodla gelen anahtarı cihaza kaydeder ve adres çubuğundan siler. */
export function takeKeyFromLink(location, history, storage) {
  const match = /^#key=([\w%.-]+)$/.exec(location?.hash || "");
  if (!match) return false;
  storage.setItem(KEY_NAME, decodeURIComponent(match[1]));
  history.replaceState(null, "", location.pathname + location.search);
  return true;
}

export function keyLabel(key) {
  const name = key.name || "Adsız anahtar";
  return key.created_ms ? `${name}, ${new Date(key.created_ms).toLocaleDateString("tr-TR", { dateStyle: "medium" })}` : name;
}
