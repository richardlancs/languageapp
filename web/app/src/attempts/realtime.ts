import { useCallback, useEffect, useRef } from 'react';
import type { WsServerMessage } from '../api/types';

type Handler = (m: WsServerMessage) => void;

export interface RealtimeLike {
  readonly isOpen: boolean;
  subscribe(fn: Handler): () => void;
  /** Recent messages, so a result that arrives before the upload response is not lost. */
  recent(): readonly WsServerMessage[];
}

/** A socket the client can also write to (Phase 3 streaming). */
export interface RealtimeSender extends RealtimeLike {
  /** Sends a JSON client message; returns its envelope id, or null when the socket is not open. */
  send(type: string, payload: unknown): string | null;
  sendBinary(data: ArrayBuffer): boolean;
  /** Resolves true once open (false after `timeoutMs`). */
  whenOpen(timeoutMs?: number): Promise<boolean>;
  /** Skip the reconnect backoff and try to connect now (no-op when open). */
  reconnect?(): void;
}

export function wsUrl(loc: Pick<Location, 'protocol' | 'host'> = location): string {
  return `${loc.protocol === 'https:' ? 'wss' : 'ws'}://${loc.host}/v1/ws`;
}

/**
 * The /v1/ws connection (cookie-authenticated). Reconnects with backoff, dedupes on message id,
 * sends a JSON ping every 25 s and ignores unknown message types.
 */
export class Realtime implements RealtimeSender {
  private ws: WebSocket | null = null;
  private handlers = new Set<Handler>();
  private seen = new Set<string>();
  private buffer: WsServerMessage[] = [];
  private retries = 0;
  private closed = false;
  private pingTimer: number | null = null;
  private retryTimer: number | null = null;
  private readonly url: string;

  constructor(url: string = wsUrl()) {
    this.url = url;
    this.connect();
  }

  get isOpen(): boolean {
    return this.ws?.readyState === WebSocket.OPEN;
  }

  private connect() {
    if (this.closed || typeof WebSocket === 'undefined') return;
    let ws: WebSocket;
    try {
      ws = new WebSocket(this.url, 'clearspeak.v1');
    } catch {
      this.scheduleReconnect();
      return;
    }
    this.ws = ws;
    ws.onopen = () => {
      this.retries = 0;
      this.pingTimer = window.setInterval(() => {
        if (ws.readyState === WebSocket.OPEN) {
          ws.send(JSON.stringify({ type: 'ping', id: crypto.randomUUID(), ts: new Date().toISOString(), payload: {} }));
        }
      }, 25_000);
    };
    ws.onmessage = (ev) => {
      let msg: WsServerMessage;
      try {
        msg = JSON.parse(String(ev.data)) as WsServerMessage;
      } catch {
        return;
      }
      if (!msg || typeof msg.type !== 'string' || typeof msg.id !== 'string') return;
      if (this.seen.has(msg.id)) return;
      this.seen.add(msg.id);
      this.buffer.push(msg);
      if (this.buffer.length > 50) this.buffer.shift();
      for (const h of this.handlers) h(msg);
    };
    ws.onclose = () => {
      if (this.pingTimer !== null) window.clearInterval(this.pingTimer);
      this.pingTimer = null;
      this.ws = null;
      this.scheduleReconnect();
    };
  }

  private scheduleReconnect() {
    if (this.closed) return;
    const delay = Math.min(10_000, 500 * 2 ** this.retries++);
    this.retryTimer = window.setTimeout(() => this.connect(), delay);
  }

  send(type: string, payload: unknown): string | null {
    if (!this.ws || this.ws.readyState !== WebSocket.OPEN) return null;
    const id = crypto.randomUUID();
    this.ws.send(JSON.stringify({ type, id, ts: new Date().toISOString(), payload }));
    return id;
  }

  sendBinary(data: ArrayBuffer): boolean {
    if (!this.ws || this.ws.readyState !== WebSocket.OPEN) return false;
    this.ws.send(data);
    return true;
  }

  whenOpen(timeoutMs = 5_000): Promise<boolean> {
    if (this.isOpen) return Promise.resolve(true);
    return new Promise((resolve) => {
      const started = Date.now();
      const id = window.setInterval(() => {
        if (this.isOpen || this.closed || Date.now() - started > timeoutMs) {
          window.clearInterval(id);
          resolve(this.isOpen);
        }
      }, 50);
    });
  }

  reconnect() {
    if (this.closed || this.ws) return;
    if (this.retryTimer !== null) window.clearTimeout(this.retryTimer);
    this.retryTimer = null;
    this.connect();
  }

  subscribe(fn: Handler): () => void {
    this.handlers.add(fn);
    return () => this.handlers.delete(fn);
  }

  recent(): readonly WsServerMessage[] {
    return this.buffer;
  }

  close() {
    this.closed = true;
    if (this.retryTimer !== null) window.clearTimeout(this.retryTimer);
    if (this.pingTimer !== null) window.clearInterval(this.pingTimer);
    this.ws?.close();
    this.ws = null;
  }
}

/**
 * One /v1/ws connection for the lifetime of a screen. Returns a stable getter (the socket is
 * created in an effect, so StrictMode's mount/unmount/mount gets a fresh one).
 */
export function useRealtime(): () => Realtime | null {
  const ref = useRef<Realtime | null>(null);
  useEffect(() => {
    ref.current = new Realtime();
    return () => {
      ref.current?.close();
      ref.current = null;
    };
  }, []);
  return useCallback(() => ref.current, []);
}
