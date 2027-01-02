import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { mediaAssets } from "./vite.media.js";

export default defineConfig({
  plugins: [react(), tailwindcss(), mediaAssets()],
  build: {
    outDir: "../crates/app/ui-dist",
    emptyOutDir: true,
    sourcemap: false,
    minify: true,
    // 3B görüntüleyici (three.js) yalnızca açılınca, yerel diskten yüklenir.
    chunkSizeWarningLimit: 800,
    rolldownOptions: {
      // pc.html: model bilgisayarı kullanırken her pencerenin üstünde duran küçük canlı panel.
      input: { index: "index.html", pc: "pc.html" },
      output: {
        codeSplitting: {
          groups: [
            { name: "vendor-react", test: /node_modules[\\/](react|react-dom)[\\/]/ },
            { name: "vendor-radix", test: /node_modules[\\/](@radix-ui|radix-ui|@floating-ui|aria-hidden|react-remove-scroll[\w-]*|react-style-singleton|use-callback-ref|use-sidecar|get-nonce)[\\/]/ },
            { name: "vendor-motion", test: /node_modules[\\/]framer-motion[\\/]/ },
            {
              name: "vendor-markdown",
              test: /node_modules[\\/](react-markdown|remark-gfm|remark-math|prism-react-renderer)[\\/]/,
            },
          ],
        },
      },
    },
  },
  server: {
    proxy: {
      "/api": "http://127.0.0.1:8765",
      "/v1": "http://127.0.0.1:8765",
    },
  },
});
