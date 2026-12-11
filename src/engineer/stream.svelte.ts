// The engineer page's live connection: one WebSocket to the app's engineer
// server, reconnecting with back-off, merged into a `Snapshot` the HUD
// widgets read through `provideLive`.

import type { LiveSource } from "../lib/live.svelte";
import type { Snapshot } from "../lib/types";
import {
  addSectors,
  CLOSE_FULL,
  CLOSE_SHARE_ENDED,
  emptyHistory,
  fieldOf,
  FULL_RETRY_MS,
  retryDelay,
  snapshotOf,
  type FastMessage,
  type Field,
  type Message,
  type SectorHistory,
} from "./merge";

/**
 * - `connecting`: first attempt
 * - `live`: messages arriving
 * - `reconnecting`: lost the app (closed, PC offline); retrying
 * - `ended`: the share was stopped; a new link is needed
 * - `denied`: the app is there but this link's token isn't valid
 * - `full`: the dashboard has its most viewers; retrying slowly
 */
export type LinkStatus = "connecting" | "live" | "reconnecting" | "ended" | "denied" | "full";

/** No message for this long means the connection is dead even if it hasn't closed. */
const STALE_MS = 5_000;

export class EngineerStream implements LiveSource {
  status = $state<LinkStatus>("connecting");
  snap = $state.raw<Snapshot | null>(null);
  sectors = $state.raw<SectorHistory>(emptyHistory());

  #token: string;
  #field: Field | null = null;
  #fast: FastMessage | null = null;
  #ws: WebSocket | null = null;
  #attempt = 0;
  #retry: ReturnType<typeof setTimeout> | undefined;
  #watchdog: ReturnType<typeof setInterval> | undefined;
  #lastMessage = 0;
  #wasLive = false;
  #stopped = false;

  constructor(token: string) {
    this.#token = token;
  }

  start() {
    this.#stopped = false;
    this.#connect();
    this.#watchdog = setInterval(() => {
      if (this.status === "live" && Date.now() - this.#lastMessage > STALE_MS) this.#drop();
    }, 1_000);
  }

  stop() {
    this.#stopped = true;
    clearTimeout(this.#retry);
    clearInterval(this.#watchdog);
    this.#ws?.close();
  }

  #connect() {
    const url = new URL("/ws", location.href);
    url.protocol = location.protocol === "https:" ? "wss:" : "ws:";
    url.searchParams.set("t", this.#token);
    const ws = new WebSocket(url);
    this.#ws = ws;
    ws.onmessage = (e) => {
      if (this.status !== "live") {
        this.status = "live";
        this.#wasLive = true;
        this.#attempt = 0;
      }
      this.#lastMessage = Date.now();
      this.#receive(JSON.parse(e.data) as Message);
    };
    ws.onclose = (e) => {
      if (this.#ws === ws) void this.#closed(e.code);
    };
  }

  /** Gives up on a connection that went quiet without closing (closing it could hang). */
  #drop() {
    const ws = this.#ws;
    this.#ws = null;
    ws?.close();
    void this.#closed(1006);
  }

  #receive(msg: Message) {
    if (msg.type === "fast") {
      this.#fast = msg;
    } else {
      this.#field = fieldOf(msg);
      this.sectors = addSectors(this.sectors, msg.sectors);
    }
    this.snap = snapshotOf(this.#field, this.#fast);
  }

  async #closed(code: number) {
    this.#ws = null;
    if (this.#stopped) return;
    if (code === CLOSE_SHARE_ENDED) {
      this.status = "ended";
      return;
    }
    if (code === CLOSE_FULL) {
      this.status = "full";
      this.#retry = setTimeout(() => this.#connect(), FULL_RETRY_MS);
      return;
    }
    // A refused token and a missing app both close the socket the same way; ask.
    if (await this.#refused()) {
      this.status = "denied";
      return;
    }
    this.status = this.#wasLive ? "reconnecting" : "connecting";
    this.#retry = setTimeout(() => this.#connect(), retryDelay(this.#attempt++));
  }

  async #refused(): Promise<boolean> {
    try {
      const res = await fetch(`/health?t=${encodeURIComponent(this.#token)}`, { cache: "no-store" });
      return res.status === 401;
    } catch {
      return false;
    }
  }
}
