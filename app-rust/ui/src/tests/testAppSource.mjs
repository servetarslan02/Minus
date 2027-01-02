// Sınamalar ana ekranın kaynağını tek metin olarak okur: App.jsx ve ondan ayrılan dosyalar.
import { readFileSync, readdirSync } from 'node:fs';

const read = (p) => readFileSync(new URL(p, import.meta.url), 'utf8').replace(/\r\n/g, '\n');

export function appSource() {
  const hooks = readdirSync(new URL('../hooks/app/', import.meta.url)).sort().map((f) => read(`../hooks/app/${f}`));
  return [read('../App.jsx'), read('../components/app/AppView.jsx'), read('../utils/features/describeStatus.js'), ...hooks].join('\n');
}
