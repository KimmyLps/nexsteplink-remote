import { expect, it } from "vitest";
import { contrast, THEMES, themeVariables } from "./looks";
import { bashSetup, formatDuration, partOf, promptText, readPrompt } from "./prompt";

const read = (text: string) => {
  const parts = readPrompt(text);
  return parts && [partOf(parts, "user"), partOf(parts, "host"), partOf(parts, "path")];
};

it("recognises the prompts that systems come with", () => {
  expect(read("deploy@web-01:/var/www/shop$ ")).toEqual(["deploy", "web-01", "/var/www/shop"]);
  expect(read("(venv) root@db:~# ")).toEqual(["root", "db", "~"]);
  expect(read("[ec2-user@ip-10-0-0-1 shop]$ ")).toEqual(["ec2-user", "ip-10-0-0-1", "shop"]);
  expect(read("kimmy@laptop ~ % ")).toEqual(["kimmy", "laptop", "~"]);
  expect(read("PS C:\\Users\\kimmy> ")).toEqual([null, "PS", "C:\\Users\\kimmy"]);
});

it("leaves everything else alone", () => {
  for (const text of ["", "$ ", ">>> ", "mail to a@b.com: $5 ", "Password for a@b: ", "a@b:~$ ls ", "db=# "]) {
    expect(readPrompt(text), text).toBeNull();
  }
});

it("keeps every character of the prompt", () => {
  for (const text of ["(venv) [a@b dir]# ", "a@b:~/x y$ ", "PS /srv> "]) {
    expect(promptText(readPrompt(text)!)).toBe(text);
  }
  expect(promptText(readPrompt("a@b:~$ echo $HOME ", true)!)).toBe("a@b:~$ ");
});

it("writes durations", () => {
  expect([40, 1840, 59_960, 125_000, 3_840_000].map(formatDuration)).toEqual(["0.0s", "1.8s", "1m 0s", "2m 5s", "1h 4m"]);
});

it("moves the setup line's cursor up by the rows it takes", () => {
  for (const columns of [40, 80, 136, 400, 700]) {
    const line = bashSetup(16, columns);
    const rows = Number(/ (\d+)$/.exec(line)![1]);
    expect(rows).toBe(Math.floor((16 + line.length) / columns) + 1);
  }
});

it("has only themes whose text can be read", () => {
  expect(THEMES).toHaveLength(12);
  for (const { id } of THEMES.slice(1)) {
    const { "--term": background, ...colors } = themeVariables(id);
    for (const name of ["--ink", "--mut", "--c-r", "--c-g", "--c-y", "--c-b", "--c-m", "--c-k"]) {
      expect(contrast(colors[name]!, background!), `${id} ${name}`).toBeGreaterThanOrEqual(4.5);
    }
  }
  expect(themeVariables("nex")).toEqual({});
});
