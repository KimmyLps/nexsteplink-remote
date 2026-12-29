// Types a server's saved commands one at a time, each once the prompt is back, so the user sees them all.

export interface OnConnectRun {
  commands: string[];
  /** How many were typed. */
  sent: number;
  /** `waiting` means that no prompt has been recognised for a while, so the user decides. */
  status: "running" | "waiting" | "done" | "stopped";
}

const PATIENCE_MS = 6000;

export class OnConnectRunner {
  private run: OnConnectRun;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    commands: string[],
    private readonly type: (command: string) => void,
    private readonly onChange: (run: OnConnectRun) => void,
  ) {
    this.run = { commands, sent: 0, status: "running" };
    this.report({});
    this.wait();
  }

  get isActive(): boolean {
    return this.run.status === "running" || this.run.status === "waiting";
  }

  /** The prompt is there and nothing is typed at it. */
  promptIsFree(): void {
    if (!this.isActive) return;
    if (this.run.sent === this.run.commands.length) return this.end("done");
    this.sendNext();
  }

  /** Types the next command at once, or ends when there is none. */
  sendNext(): void {
    if (!this.isActive) return;
    const command = this.run.commands[this.run.sent];
    if (command === undefined) return this.end("done");
    this.report({ sent: this.run.sent + 1, status: "running" });
    this.wait();
    this.type(command);
  }

  /** Leaves the rest untyped. What is running carries on. */
  stop(): void {
    if (this.isActive) this.end(this.run.sent === this.run.commands.length ? "done" : "stopped");
  }

  private end(status: "done" | "stopped"): void {
    clearTimeout(this.timer);
    this.report({ status });
  }

  private wait(): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      // With nothing left to type there is nothing to decide.
      if (this.run.sent === this.run.commands.length) this.end("done");
      else this.report({ status: "waiting" });
    }, PATIENCE_MS);
  }

  private report(change: Partial<OnConnectRun>): void {
    this.run = { ...this.run, ...change };
    this.onChange(this.run);
  }
}
