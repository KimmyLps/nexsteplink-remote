/** The window at the end of the aisle: one command, three servers, and Production left alone. */

const answers: Record<string, Record<string, [number, string]>> = {
  "uptime -p": {
    "api-staging": [260, "up 3 weeks, 2 days, 4 hours"],
    "worker-staging": [410, "up 3 weeks, 2 days, 4 hours"],
    "build-runner": [180, "up 6 days, 19 hours"],
  },
  "df -h /": {
    "api-staging": [300, "Filesystem  Size  Used Use%\n/dev/vda1    80G   31G  39%"],
    "worker-staging": [460, "Filesystem  Size  Used Use%\n/dev/vda1    80G   46G  58%"],
    "build-runner": [220, "Filesystem  Size  Used Use%\n/dev/sda2   250G  121G  49%"],
  },
  "systemctl is-active docker": {
    "api-staging": [340, "active"],
    "worker-staging": [520, "active"],
    "build-runner": [240, "active"],
  },
};
const paths = ["/", "/cart", "/api/products", "/checkout", "/api/search", "/account", "/api/cart"];
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));

export function startDemo(root: HTMLElement, options: { moves: () => boolean; onSend: () => void }) {
  const panes = [...root.querySelectorAll<HTMLElement>(".pane:not(.prod)")].map((pane) => {
    const { host = "", user = "", path = "" } = pane.dataset;
    const pre = pane.querySelector("pre")!;
    const line = () => {
      const row = document.createElement("div");
      row.className = "line";
      const prompt = document.createElement("span");
      for (const text of [user, host, path]) prompt.append(Object.assign(document.createElement("i"), { textContent: text }));
      const typed = document.createElement("b");
      row.append(prompt, typed);
      pre.append(row);
      return typed;
    };
    return { host, pre, line, typed: line() };
  });
  const buttons = [...root.querySelectorAll<HTMLButtonElement>("[data-run]")];
  let busy = false;
  let touched = 0;

  async function send(command: string) {
    if (busy) return;
    busy = true;
    for (const button of buttons) button.toggleAttribute("data-on", button.dataset.run === command);
    if (options.moves())
      for (let i = 1; i <= command.length; i++) {
        for (const pane of panes) pane.typed.textContent = command.slice(0, i);
        await wait(38 + (i % 3) * 14);
      }
    for (const pane of panes) pane.typed.textContent = command;
    options.onSend();
    await Promise.all(
      panes.map(async (pane) => {
        const [time, text] = answers[command]?.[pane.host] ?? [100, ""];
        await wait(options.moves() ? time * 1.6 : 0);
        const took = document.createElement("small");
        took.textContent = `${(time / 1000).toFixed(1)}s`;
        pane.typed.parentElement!.append(took);
        pane.typed.parentElement!.classList.add("done");
        pane.pre.append(Object.assign(document.createElement("div"), { textContent: text }));
        pane.typed = pane.line();
        while (pane.pre.scrollHeight > pane.pre.clientHeight + 2 && pane.pre.childElementCount > 1) pane.pre.firstElementChild!.remove();
      }),
    );
    busy = false;
  }

  for (const button of buttons)
    button.addEventListener("click", () => {
      touched = Date.now();
      void send(button.dataset.run!);
    });

  // Production has its own log running and takes no part in the shared command.
  const log = root.querySelector(".prod pre")!;
  let seconds = 4;
  const request = () => {
    seconds += 1 + Math.floor(Math.random() * 3);
    const time = `09:${String(12 + Math.floor(seconds / 60)).padStart(2, "0")}:${String(seconds % 60).padStart(2, "0")}`;
    const row = document.createElement("div");
    row.append(Object.assign(document.createElement("small"), { textContent: time }), ` GET ${paths[Math.floor(Math.random() * paths.length)]} `, Object.assign(document.createElement("b"), { textContent: "200" }), ` ${4 + Math.floor(Math.random() * 40)}ms`);
    log.append(row);
    while (log.childElementCount > 26) log.firstElementChild!.remove();
  };
  for (let i = 0; i < 24; i++) request();
  setInterval(() => options.moves() && request(), 900);

  let next = 0;
  setInterval(() => {
    if (!options.moves() || Date.now() - touched < 15000) return;
    void send(buttons[next++ % buttons.length]!.dataset.run!);
  }, 5200);
  setTimeout(() => void send(buttons[next++]!.dataset.run!), 900);
}
