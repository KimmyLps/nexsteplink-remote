import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";

/** The font packages also list WOFF files, for browsers older than any the app runs in. */
const onlyWoff2: Plugin = {
  name: "only-woff2",
  enforce: "pre",
  transform(code, id) {
    if (!id.includes("@fontsource")) return null;
    return code.replace(/,\s*url\([^)]*\.woff\)\s*format\([^)]*\)/g, "");
  },
};

export default defineConfig({
  plugins: [onlyWoff2, react()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  // The oldest system webviews the app supports: Safari on macOS 13 and WebKitGTK 2.40.
  build: { target: ["safari16.4", "chrome111"], chunkSizeWarningLimit: 900, assetsInlineLimit: 0 },
});
