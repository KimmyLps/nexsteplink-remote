import { Terminal } from "@xterm/xterm";
import { beforeEach, expect, test } from "vitest";
import { CommandLine, forgetCommands } from "./commandLine";

const PROMPT = "me@web:~$ ";

/** A terminal with a pretend shell: keys reach it, and the test writes what the shell answers. */
function open(owner = "web") {
  const terminal = new Terminal({ allowProposedApi: true, cols: 40, rows: 10 });
  const sent: string[] = [];
  const line = new CommandLine(terminal, () => owner, { colors: {}, color: true, suggest: true });
  terminal.onData((data) => sent.push(data));
  const write = (text: string) => new Promise<void>((done) => terminal.write(text, done));
  const type = async (text: string, echo = text) => {
    for (const key of text) terminal.input(key);
    await write(echo);
  };
  const run = async (command: string, output = "") => {
    await type(command);
    terminal.input("\r");
    await write(`\r\n${output}${PROMPT}`);
  };
  /** What the right arrow would type. */
  const accepted = () => (line.accept() ? sent.at(-1) : null);
  return { terminal, line, write, type, run, accepted };
}

beforeEach(forgetCommands);

test("the rest of a past command is offered on the same server only", async () => {
  const web = open();
  await web.write(PROMPT);
  await web.run("ls -la /var/log", "total 0\r\n");
  await web.type("ls");
  expect(web.accepted()).toBe(" -la /var/log");
  const other = open("db");
  await other.write(PROMPT);
  await other.type("ls");
  expect(other.accepted()).toBeNull();
});

test("hidden input is never remembered", async () => {
  const { terminal, write, type, run, accepted } = open();
  await write(PROMPT);
  await type("sudo ls");
  terminal.input("\r");
  await write("\r\n[sudo] password for me: ");
  await type("hunter2", "");
  terminal.input("\r");
  await write(`\r\n${PROMPT}`);
  await type("hun");
  expect(accepted()).toBeNull();
  await write("\x1b[3D\x1b[K");
  await run(" secret --token abc");
  await type(" sec");
  expect(accepted()).toBeNull();
});

test("a late echo is waited for", async () => {
  const { terminal, write, type, accepted } = open();
  await write(PROMPT);
  await type("ec");
  terminal.input("ho hello");
  terminal.input("\r");
  await write("ho hello");
  await write(`\r\nhello\r\n${PROMPT}`);
  await type("echo", "ec");
  expect(accepted()).toBeNull();
  await write("ho");
  expect(accepted()).toBe(" hello");
});

test("commands longer than a row are read whole", async () => {
  const { write, type, run, accepted } = open();
  const long = `echo ${"abcdefgh ".repeat(6)}end`;
  await write(PROMPT);
  await run(long);
  await type("echo a");
  expect(accepted()).toBe(long.slice(6));
});

test("other programs' prompts are left alone", async () => {
  const { write, type, accepted } = open();
  for (const prompt of ["shop=# ", ">>> ", "mysql> "]) {
    await write(`\r\n${prompt}`);
    await type("select 1;");
    await type("\r", `\r\n${prompt}`);
    await type("sel");
    expect(accepted()).toBeNull();
  }
});
