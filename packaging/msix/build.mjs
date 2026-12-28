// Makes the Microsoft Store package from a finished release build. See README.md.
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { packMsix } from "./msix.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "../..");
const target = join(root, "src-tauri/target");

function fail(message) {
  console.error(message);
  process.exit(1);
}

const values = JSON.parse(readFileSync(join(here, "store.json"), "utf8"));
const isPlaceholder = /^CN=[0-]+$/.test(values.publisher);
if (isPlaceholder && !process.argv.includes("--trial")) {
  fail("Fill in packaging/msix/store.json from Partner Center first, or pass --trial to check the package.");
}
const version = values.packageVersion.split(".").map(Number);
const isAllowed = version.length === 4 && version.every((part) => Number.isInteger(part) && part >= 0 && part <= 65535);
if (!isAllowed || version[0] === 0 || version[3] !== 0) {
  fail("packageVersion must look like 1.2.3.0: the first number can't be 0 and the Store keeps the last one.");
}

const builds = [join(target, "x86_64-pc-windows-gnu/release"), join(target, "release")];
const build = builds.find((folder) => existsSync(join(folder, "nex-remote.exe")));
if (!build) fail("Build the app for Windows first: npm run tauri build");

const names = ["nex-remote.exe"];
// Only builds made with the GNU toolchain need this next to the program.
if (build.includes("gnu")) names.push("WebView2Loader.dll");
const files = names.map((name) => ({ name, data: readFileSync(join(build, name)) }));
for (const name of readdirSync(join(here, "assets")).sort()) {
  files.push({ name: `assets/${name}`, data: readFileSync(join(here, "assets", name)) });
}

const escapes = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" };
const manifest = readFileSync(join(here, "AppxManifest.xml"), "utf8").replace(/\{\{(\w+)\}\}/g, (_, name) => {
  if (!values[name]) fail(`${name} is missing from store.json`);
  return values[name].replace(/[&<>"]/g, (character) => escapes[character]);
});
files.push({ name: "AppxManifest.xml", data: Buffer.from(manifest) });

const out = join(target, "msix");
mkdirSync(out, { recursive: true });
const path = join(out, `Nex-Remote-${values.packageVersion}-x64${isPlaceholder ? "-trial" : ""}.msix`);
writeFileSync(path, packMsix(files));
console.log(path);
