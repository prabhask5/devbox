const FIRST = 500;
const LONGEST = 15_000;

/** A WebSocket of one page's own, a chat's or a terminal's: it comes back by itself until it is
 * closed. The other side says how things stand each time it does. */
export class Wire {
  private socket: WebSocket | undefined;
  private wait = FIRST;
  private retry: ReturnType<typeof setTimeout> | undefined;
  private done = false;
  private waiting: (string | Uint8Array<ArrayBuffer>)[] = [];

  constructor(
    private readonly url: () => string,
    private readonly got: (data: string | ArrayBuffer) => void,
    private readonly line: (up: boolean) => void = () => undefined,
  ) {
    this.connect();
    addEventListener("online", this.now);
    document.addEventListener("visibilitychange", this.now);
  }

  private readonly now = (): void => {
    if (this.done || this.socket !== undefined || document.visibilityState !== "visible") return;
    clearTimeout(this.retry);
    this.wait = FIRST;
    this.connect();
  };

  private connect(): void {
    const s = new WebSocket(this.url());
    s.binaryType = "arraybuffer";
    this.socket = s;
    s.onopen = () => {
      if (this.socket !== s) return;
      this.wait = FIRST;
      this.line(true);
      for (const m of this.waiting.splice(0)) s.send(m);
    };
    s.onmessage = (m) => {
      if (this.socket === s) this.got(m.data as string | ArrayBuffer);
    };
    s.onclose = () => {
      if (this.socket !== s) return;
      this.socket = undefined;
      if (this.done) return;
      this.line(false);
      this.retry = setTimeout(() => {
        this.connect();
      }, this.wait);
      this.wait = Math.min(LONGEST, this.wait * 2);
    };
  }

  /** Sends now, or not at all: a key that was pressed while the line was down is not a key that is
   * pressed later. What is sent while the first connection is made waits for it. */
  send(data: string | Uint8Array<ArrayBuffer>): void {
    if (this.socket?.readyState === WebSocket.OPEN) this.socket.send(data);
    else if (this.socket?.readyState === WebSocket.CONNECTING && this.waiting.length < 100)
      this.waiting.push(data);
  }

  close(): void {
    this.done = true;
    clearTimeout(this.retry);
    removeEventListener("online", this.now);
    document.removeEventListener("visibilitychange", this.now);
    const s = this.socket;
    this.socket = undefined;
    s?.close();
  }
}
