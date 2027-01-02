import "@fontsource-variable/anuphan";
import "@fontsource-variable/jetbrains-mono";
import { everything, tour } from "./content";
import { startDemo } from "./demo";
import { createHall } from "./hall";

const one = <T extends Element>(selector: string, root: ParentNode = document) => root.querySelector<T>(selector)!;
const all = <T extends Element>(selector: string, root: ParentNode = document) => [...root.querySelectorAll<T>(selector)];
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const make = <K extends keyof HTMLElementTagNameMap>(tag: K, props: Partial<HTMLElementTagNameMap[K]> = {}, ...children: (Node | string)[]) => {
  const element = Object.assign(document.createElement(tag), props);
  element.append(...children);
  return element;
};

/* Motion: off when the system asks for less, and with the button on the first screen. */
const calm = matchMedia("(prefers-reduced-motion: reduce)");
const still = one<HTMLButtonElement>(".still");
let paused = false;
const moves = () => !paused && !calm.matches && !document.hidden;
still.addEventListener("click", () => {
  paused = !paused;
  still.setAttribute("aria-pressed", String(paused));
  one("span", still).textContent = paused ? "Play motion" : "Pause motion";
  document.documentElement.classList.toggle("paused", paused);
  request();
});

/* The first screen: scrolling walks down the aisle until the app window fills the view. */
const stage = one<HTMLElement>(".stage");
const view = one<HTMLElement>(".view");
const win = one<HTMLElement>(".win");
const intro = one<HTMLElement>(".intro");
const hall = createHall(one<HTMLCanvasElement>(".hall"));
const pointer = { x: 0, y: 0, atX: 0, atY: 0 };
let clock = 0;
let last = 0;
let wave = -1;
let frame = 0;
let inView = true;

function paint(now: number) {
  frame = 0;
  const step = Math.min((now - last) / 1000, 0.05);
  last = now;
  if (moves()) {
    clock += step;
    if (wave >= 0) wave = wave > 4 ? -1 : wave + step;
    pointer.atX += (pointer.x - pointer.atX) * 0.05;
    pointer.atY += (pointer.y - pointer.atY) * 0.05;
  }
  const { clientWidth: width, clientHeight: height } = view;
  const narrow = width < 900;
  const room = stage.offsetHeight - height;
  const walked = calm.matches ? 0 : Math.min(1, Math.max(0, -stage.getBoundingClientRect().top / (room * 0.82 || 1)));
  const from = 11;
  const to = narrow ? 4.4 : 2.7;
  const distance = from * (to / from) ** walked;
  const settle = walked * walked * (3 - 2 * walked);
  const x = (narrow ? 0 : 0.42) * (1 - settle);
  const y = (narrow ? -0.56 : -0.06) * (1 - settle) + 0.02 * settle;
  hall?.draw({ distance, x, y, lean: [pointer.atX * 0.14, pointer.atY * 0.06] }, clock, wave);
  if (!calm.matches) {
    win.style.transform = `translate(-50%, -50%) translate(${(x * width) / 2}px, ${(-y * height) / 2}px) scale(${to / distance})`;
    const leave = Math.min(1, walked / 0.42);
    intro.style.opacity = String(1 - leave);
    intro.style.transform = `translateX(${-leave * 60}px)`;
    intro.style.visibility = leave === 1 ? "hidden" : "visible";
    win.toggleAttribute("inert", walked < 0.7);
  }
  if (moves() && inView) request();
}
function request() {
  frame ||= requestAnimationFrame(paint);
}
new ResizeObserver(() => {
  hall?.resize(view.clientWidth, view.clientHeight);
  paint(performance.now());
}).observe(view);
new IntersectionObserver(([entry]) => {
  inView = entry!.isIntersecting;
  request();
}).observe(stage);
addEventListener("scroll", () => inView && request(), { passive: true });
document.addEventListener("visibilitychange", request);
calm.addEventListener("change", () => {
  win.removeAttribute("style");
  win.removeAttribute("inert");
  intro.removeAttribute("style");
  request();
});
addEventListener("pointermove", (event) => {
  if (event.pointerType !== "mouse") return;
  pointer.x = (event.clientX / innerWidth) * 2 - 1;
  pointer.y = 1 - (event.clientY / innerHeight) * 2;
});
startDemo(win, {
  moves: () => moves() && inView,
  onSend: () => {
    wave = 0;
  },
});

/* The tour: the picture follows the text. */
const steps = tour.map(({ title, text, image, alt }) => {
  const size = { width: 1920, height: 1200, loading: "lazy", decoding: "async" } as const;
  const shot = make("img", { ...size, src: image, alt });
  one("#shots").append(shot);
  const step = make("article", {}, make("h3", { textContent: title }), make("p", { textContent: text }), make("div", { className: "inline" }, make("img", { ...size, src: image, alt })));
  one("#steps").append(step);
  return { step, shot };
});
steps[0]?.step.classList.add("on");
steps[0]?.shot.classList.add("on");
const follow = new IntersectionObserver(
  (entries) => {
    for (const { isIntersecting, target } of entries)
      if (isIntersecting) for (const { step, shot } of steps) for (const part of [step, shot]) part.classList.toggle("on", step === target);
  },
  { rootMargin: "-48% 0px -48% 0px" },
);
for (const { step } of steps) follow.observe(step);
const hue = one<HTMLButtonElement>(".hue");
hue.addEventListener("click", () => {
  const real = one(".tour").classList.toggle("real");
  hue.setAttribute("aria-pressed", String(real));
});

/* VPN switches. */
for (const row of all<HTMLElement>("#routes .row:not(.rest)")) {
  const toggle = one<HTMLButtonElement>("button", row);
  toggle.addEventListener("click", () => {
    const on = toggle.getAttribute("aria-checked") !== "true";
    toggle.setAttribute("aria-checked", String(on));
    one("p small", row).textContent = on ? "Connected" : "Waiting for its VPN";
  });
}

/* The sample release. */
const run = one<HTMLElement>("#run");
const say = one<HTMLElement>(".say", run);
const version = one<HTMLOutputElement>("#ver");
const stages = all<HTMLElement>("li", run);
const pods = all<HTMLElement>(".pods i", run);
const starts = all<HTMLButtonElement>("[data-go]", run);
const tell = (text: string, ...buttons: HTMLButtonElement[]) => say.replaceChildren(make("p", { textContent: text }), ...buttons);
const button = (text: string, main: boolean, act: () => void) => make("button", { type: "button", className: main ? "btn main" : "btn", textContent: text, onclick: act });
const reset = () => {
  for (const part of [...stages, ...pods]) part.className = "";
};
async function release(place: string) {
  reset();
  version.value = "1.4.1";
  for (const start of starts) start.disabled = true;
  const notes = ["Pulling the code on build-runner.", "Building storefront-web:1.4.2.", "Pushing the image to the registry.", `Changing ${place} to 1.4.2 in Rancher.`];
  for (const [i, note] of notes.entries()) {
    stages[i]!.className = "now";
    tell(note);
    await wait(i === 1 ? 1900 : 1000);
    stages[i]!.className = "done";
  }
  version.value = "1.4.2";
  stages[4]!.className = "now";
  for (const [i, pod] of pods.entries()) {
    tell(`${i} of 3 new pods ready.`);
    pod.className = "now";
    await wait(750);
    pod.className = "done";
  }
  stages[4]!.className = "done";
  for (const start of starts) start.disabled = false;
  tell(
    `${place} runs 1.4.2. All 3 pods are ready.`,
    button("Go back to 1.4.1", false, () => {
      reset();
      version.value = "1.4.1";
      tell(`${place} is back on 1.4.1.`);
    }),
  );
}
for (const start of starts)
  start.addEventListener("click", () => {
    if (start.dataset.go !== "Production") return void release("UAT");
    reset();
    const yes = button("Yes, release", true, () => void release("Production"));
    tell("Release 1.4.2 to Production?", yes, button("Not now", false, () => tell("Nothing was released.")));
    yes.focus();
  });

/* The full list. */
one("#all").append(...everything.map(([name, items]) => make("div", {}, make("h3", { textContent: name }), make("ul", {}, ...items.map((item) => make("li", { textContent: item }))))));

/* Downloads: the button on the first screen offers the file for this computer. */
const agent = navigator.userAgent;
const system = /Android|iPhone|iPad|Mobile/.test(agent) || navigator.maxTouchPoints > 2 && /Mac/.test(agent) ? "" : /Windows/.test(agent) ? "windows" : /Mac/.test(agent) ? "macos" : /Linux/.test(agent) ? "linux" : "";
if (system) {
  const card = one<HTMLElement>(`[data-os=${system}]`);
  card.classList.add("yours");
  const get = one<HTMLAnchorElement>("#get");
  get.textContent = `Download for ${one("h3", card).textContent}`;
  if (system !== "linux") get.href = one<HTMLAnchorElement>("a", card).href;
}
for (const copy of all<HTMLButtonElement>("[data-copy]"))
  copy.addEventListener("click", () => {
    navigator.clipboard.writeText(one("code", copy.parentElement!).textContent).then(
      () => (copy.textContent = "Copied"),
      () => (copy.textContent = "Press Ctrl+C"),
    );
    setTimeout(() => (copy.textContent = "Copy"), 1800);
  });

/*
 * A new release has no files until its builds end. Until then the buttons point to the newest release that has
 * them all. Without an answer from GitHub they keep the address of the latest release, and no version is named.
 */
interface Release {
  tag_name: string;
  draft: boolean;
  prerelease: boolean;
  assets: { name: string; state: string }[];
}
const latest = "/releases/latest/download/";
const downloads = all<HTMLAnchorElement>(`a[href*="${latest}"]`);
const names = downloads.map((link) => link.href.split(latest)[1]!);
fetch("https://api.github.com/repos/KimmyLps/nexsteplink-remote/releases?per_page=10")
  .then((answer) => (answer.ok ? (answer.json() as Promise<Release[]>) : []))
  .then((releases) => {
    const ready = releases.find(({ draft, prerelease, assets }) => !draft && !prerelease && names.every((name) => assets.some((file) => file.name === name && file.state === "uploaded")));
    if (!ready) return;
    for (const link of downloads) link.href = link.href.replace(latest, `/releases/download/${encodeURIComponent(ready.tag_name)}/`);
    one("#version").textContent = `Latest version ${ready.tag_name.replace(/^v/, "")}.`;
  })
  .catch(() => undefined);
