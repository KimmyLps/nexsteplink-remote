import { defineConfig, type Plugin } from "vite";

/** The font packages also list WOFF files, for browsers older than any the site supports. */
const onlyWoff2: Plugin = {
  name: "only-woff2",
  enforce: "pre",
  transform(code, id) {
    if (!id.includes("@fontsource")) return null;
    return code.replace(/,\s*url\([^)]*\.woff\)\s*format\([^)]*\)/g, "");
  },
};

// Relative addresses, so that the site works at the root of a domain and in a folder of one.
export default defineConfig({
  base: "./",
  plugins: [onlyWoff2],
  server: { port: 1430, fs: { allow: [".."] } },
  build: { outDir: "dist", emptyOutDir: true, target: ["safari16.4", "chrome111", "firefox115"], assetsInlineLimit: 0 },
});
