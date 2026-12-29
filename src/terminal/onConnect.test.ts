import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { OnConnectRunner, type OnConnectRun } from "./onConnect";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

function start(commands: string[]) {
  const typed: string[] = [];
  const seen: OnConnectRun[] = [];
  const runner = new OnConnectRunner(commands, (command) => typed.push(command), (run) => seen.push(run));
  return { runner, typed, status: () => seen.at(-1)!.status };
}

test("types each command only when the prompt is back", () => {
  const { runner, typed, status } = start(["cd /srv", "ls"]);
  expect(typed).toEqual([]);
  runner.promptIsFree();
  expect(typed).toEqual(["cd /srv"]);
  runner.promptIsFree();
  expect(typed).toEqual(["cd /srv", "ls"]);
  expect(status()).toBe("running");
  runner.promptIsFree();
  runner.promptIsFree();
  expect(status()).toBe("done");
  expect(typed).toHaveLength(2);
});

test("asks when no prompt is recognised, and goes on when one appears", () => {
  const { runner, typed, status } = start(["a", "b", "c"]);
  vi.advanceTimersByTime(6000);
  expect(status()).toBe("waiting");
  expect(typed).toEqual([]);
  runner.sendNext();
  expect([typed, status()]).toEqual([["a"], "running"]);
  vi.advanceTimersByTime(6000);
  runner.promptIsFree();
  expect([typed, status()]).toEqual([["a", "b"], "running"]);
});

test("stopping leaves the rest untyped", () => {
  const { runner, typed, status } = start(["a", "b"]);
  runner.promptIsFree();
  runner.stop();
  runner.promptIsFree();
  runner.sendNext();
  vi.advanceTimersByTime(10_000);
  expect([typed, status()]).toEqual([["a"], "stopped"]);
});
