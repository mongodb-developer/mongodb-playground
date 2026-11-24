// SPDX-License-Identifier: SSPL-1.0
//
// The few bytes the page needs to talk to the proxy the way the Compass web client does: a BSON header
// {v, sa, sp, da, dp, sz} followed by the bytes of one virtual TCP stream, which carries MongoDB OP_MSG messages (see
// crates/compass/src/mux.rs and Compass's multiplex-link.ts). This is deliberately tiny: it covers the handshake, ping
// and a collection listing, not the full BSON spec.

const OP_MSG = 2013;

export type Bsonish = string | number | boolean | null | Bsonish[] | { [k: string]: Bsonish };

const enc = new TextEncoder();
const dec = new TextDecoder();

function cstr(s: string): Uint8Array {
  return enc.encode(s + '\0');
}

function concat(parts: Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

function i32(n: number): Uint8Array {
  const b = new Uint8Array(4);
  new DataView(b.buffer).setInt32(0, n, true);
  return b;
}

/** A BSON document from string, int32 and nested-object values (enough for commands). */
export function encodeDoc(d: Record<string, string | number | { [k: string]: string | number }>): Uint8Array {
  const body: Uint8Array[] = [];
  for (const [k, v] of Object.entries(d)) {
    if (typeof v === 'string') {
      const s = enc.encode(v + '\0');
      body.push(new Uint8Array([0x02]), cstr(k), i32(s.length), s);
    } else if (typeof v === 'number') {
      body.push(new Uint8Array([0x10]), cstr(k), i32(v));
    } else {
      body.push(new Uint8Array([0x03]), cstr(k), encodeDoc(v));
    }
  }
  const inner = concat(body);
  return concat([i32(inner.length + 5), inner, new Uint8Array([0])]);
}

/** An OP_MSG carrying `command` as its body section. */
export function encodeMsg(requestId: number, command: Record<string, string | number | { [k: string]: string | number }>): ArrayBuffer {
  const doc = encodeDoc(command);
  const total = 16 + 4 + 1 + doc.length;
  const out = new Uint8Array(total);
  const v = new DataView(out.buffer);
  v.setInt32(0, total, true);
  v.setInt32(4, requestId, true);
  v.setInt32(8, 0, true);
  v.setInt32(12, OP_MSG, true);
  v.setUint32(16, 0, true); // flags
  out[20] = 0; // kind 0
  out.set(doc, 21);
  return out.buffer;
}

/** One tunnel frame for the stream `port`: the header, then the wire message. */
export function encodeFrame(port: number, wireMessage: ArrayBuffer): ArrayBuffer {
  const payload = new Uint8Array(wireMessage);
  const header = encodeDoc({ v: 1, sa: 'a', sp: port, da: 'playground', dp: 27017, sz: payload.length });
  const out = new Uint8Array(header.length + payload.length);
  out.set(header, 0);
  out.set(payload, header.length);
  return out.buffer;
}

function readDoc(v: DataView, at: number): [{ [k: string]: Bsonish }, number] {
  const len = v.getInt32(at, true);
  const end = at + len;
  const out: { [k: string]: Bsonish } = {};
  let p = at + 4;
  while (p < end - 1) {
    const type = v.getUint8(p++);
    let q = p;
    while (v.getUint8(q) !== 0) q++;
    const key = dec.decode(new Uint8Array(v.buffer, v.byteOffset + p, q - p));
    p = q + 1;
    switch (type) {
      case 0x01:
        out[key] = v.getFloat64(p, true);
        p += 8;
        break;
      case 0x02: {
        const n = v.getInt32(p, true);
        out[key] = dec.decode(new Uint8Array(v.buffer, v.byteOffset + p + 4, n - 1));
        p += 4 + n;
        break;
      }
      case 0x03:
      case 0x04: {
        const [d, next] = readDoc(v, p);
        out[key] = type === 0x04 ? Object.values(d) : d;
        p = next;
        break;
      }
      case 0x08:
        out[key] = v.getUint8(p) === 1;
        p += 1;
        break;
      case 0x09:
      case 0x12:
        out[key] = Number(v.getBigInt64(p, true));
        p += 8;
        break;
      case 0x0a:
        out[key] = null;
        break;
      case 0x10:
        out[key] = v.getInt32(p, true);
        p += 4;
        break;
      default:
        // Types this page never asks for (ObjectId, binary, ...): stop reading rather than guess.
        return [out, end];
    }
  }
  return [out, end];
}

/** The `responseTo` and the body document of an OP_MSG or OP_REPLY. */
export function decodeReply(buf: ArrayBuffer): { responseTo: number; doc: { [k: string]: Bsonish } } {
  const v = new DataView(buf);
  if (v.getInt32(0, true) !== buf.byteLength) throw new Error('bad wire message length');
  const responseTo = v.getInt32(8, true);
  const op = v.getInt32(12, true);
  if (op === OP_MSG) return { responseTo, doc: readDoc(v, 21)[0] };
  if (op === 1) return { responseTo, doc: readDoc(v, 36)[0] };
  throw new Error(`unexpected opcode ${op}`);
}

/** A server frame: the client port it is for (`dp`), `er` when the stream was closed with an error, and the payload. */
export function decodeFrame(buf: ArrayBuffer): { port: number; error?: string; payload: ArrayBuffer; header: { [k: string]: Bsonish } } {
  const v = new DataView(buf);
  const [header, end] = readDoc(v, 0);
  return {
    header,
    port: Number(header.dp),
    error: header.v === -1 ? String(header.er ?? 'stream closed') : undefined,
    payload: buf.slice(end),
  };
}

/** The countdown the proxy sends about the session (see crates/compass/src/mux.rs `session_frame`), or null for other frames. */
export interface SessionTiming {
  /** When the session ends, as a `Date.now()` value. */
  endsAt: number;
  /** When it is closed for inactivity unless a command arrives. */
  idleAt: number;
  /** Set on the last frame: "idle" or "limit" (the proxy ended it) or "closed" (the connection dropped). */
  ended?: string;
}

export function sessionTiming(buf: ArrayBuffer, now = Date.now()): SessionTiming | null {
  let header: { [k: string]: Bsonish };
  try {
    header = decodeFrame(buf).header;
  } catch {
    return null;
  }
  const s = header.sandbox;
  if (!s || typeof s !== 'object' || Array.isArray(s)) return null;
  const ended = typeof s.ended === 'string' ? s.ended : undefined;
  return { endsAt: now + Number(s.endsInMs), idleAt: now + Number(s.idleInMs), ended };
}

/** m:ss for a number of milliseconds. */
export function clock(ms: number): string {
  const total = Math.max(0, Math.ceil(ms / 1000));
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, '0')}`;
}

/**
 * The reply carried by a server frame, or null for a frame that carries none: the proxy also sends header-only frames about
 * the session itself (the countdown, `dp` 0), which are not answers to a command. Throws if the proxy closed the stream.
 */
export function streamReply(buf: ArrayBuffer): { port: number; doc: { [k: string]: Bsonish } } | null {
  const { port, error, payload } = decodeFrame(buf);
  if (error) throw new Error(error);
  if (port === 0 || payload.byteLength === 0) return null;
  return { port, doc: decodeReply(payload).doc };
}
