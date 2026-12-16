// SPDX-License-Identifier: SSPL-1.0
import { describe, expect, it } from 'vitest';
import { clock, decodeFrame, decodeReply, encodeDoc, encodeFrame, encodeMsg, sessionTiming, streamReply } from './wire';

describe('wire', () => {
  it('encodes an OP_MSG exactly as the proxy expects (header, flags, kind 0, BSON body)', () => {
    const b = new Uint8Array(encodeMsg(7, { ping: 1, $db: 'playground' }));
    const v = new DataView(b.buffer);
    expect(v.getInt32(0, true)).toBe(b.length);
    expect(v.getInt32(4, true)).toBe(7);
    expect(v.getInt32(12, true)).toBe(2013);
    expect(b[20]).toBe(0);
    // BSON: length, 0x10 "ping" 1, 0x02 "$db" "playground", terminator
    expect(v.getInt32(21, true)).toBe(b.length - 21);
    expect(b[25]).toBe(0x10);
    expect(b[b.length - 1]).toBe(0);
  });

  it('round-trips a command body through decodeReply', () => {
    const b = encodeMsg(3, { hello: 1, $db: 'admin', nested: { a: 'x', n: 2 } });
    const { doc } = decodeReply(b);
    expect(doc).toEqual({ hello: 1, $db: 'admin', nested: { a: 'x', n: 2 } });
  });

  it('reads the reply fields the page shows', () => {
    // {ok: 1.0, ismaster: true, maxWireVersion: 21} as an OP_MSG with responseTo 5
    const body = new Uint8Array([
      0x2a, 0, 0, 0, 0x01, 0x6f, 0x6b, 0, 0, 0, 0, 0, 0, 0, 0xf0, 0x3f, 0x08, 0x69, 0x73, 0x6d, 0x61, 0x73, 0x74, 0x65, 0x72, 0,
      1, 0x10, 0x6d, 0x61, 0x78, 0x57, 0x69, 0x72, 0x65, 0x56, 0x65, 0x72, 0x73, 0x69, 0x6f, 0x6e, 0, 21, 0, 0, 0, 0,
    ]);
    const total = 21 + body.length;
    const out = new Uint8Array(total);
    const v = new DataView(out.buffer);
    v.setInt32(0, total, true);
    v.setInt32(8, 5, true);
    v.setInt32(12, 2013, true);
    out.set(body, 21);
    v.setInt32(21, body.length, true);
    const { responseTo, doc } = decodeReply(out.buffer);
    expect(responseTo).toBe(5);
    expect(doc).toEqual({ ok: 1, ismaster: true, maxWireVersion: 21 });
  });

  it('wraps a wire message in the tunnel header the proxy expects', () => {
    const msg = encodeMsg(1, { ping: 1 });
    const frame = new Uint8Array(encodeFrame(4, msg));
    const headerLen = new DataView(frame.buffer).getInt32(0, true);
    // the header is a BSON document, then exactly the wire message
    expect(frame.length).toBe(headerLen + msg.byteLength);
    expect(frame.slice(headerLen)).toEqual(new Uint8Array(msg));
    const text = new TextDecoder().decode(frame.slice(0, headerLen));
    for (const k of ['v', 'sa', 'sp', 'da', 'dp', 'sz']) expect(text).toContain(k);
  });

  it('reads a server frame: the client port in dp, the payload after the header', () => {
    // header {v:1, dp:4, sz:3} then 3 bytes
    const header = new Uint8Array([
      0x1b, 0, 0, 0, 0x10, 0x76, 0, 1, 0, 0, 0, 0x10, 0x64, 0x70, 0, 4, 0, 0, 0, 0x10, 0x73, 0x7a, 0, 3, 0, 0, 0, 0,
    ]);
    const frame = new Uint8Array(header.length + 3);
    frame.set(header, 0);
    frame.set([7, 8, 9], header.length);
    new DataView(frame.buffer).setInt32(0, header.length, true);
    const out = decodeFrame(frame.buffer);
    expect(out.port).toBe(4);
    expect(out.error).toBeUndefined();
    expect(new Uint8Array(out.payload)).toEqual(new Uint8Array([7, 8, 9]));
  });

  it('rejects a message whose length does not match', () => {
    const b = new Uint8Array(encodeMsg(1, { ping: 1 }));
    expect(() => decodeReply(b.slice(0, b.length - 1).buffer)).toThrow();
  });

  it('reads the session countdown the proxy sends, and ignores other frames', () => {
    const frame = (extra: object) => {
      const b = encodeDoc({ v: 1, sa: 'localhost', sp: 0, da: 'localhost', dp: 0, sz: 0, ...extra } as never);
      return b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength) as ArrayBuffer;
    };
    const t = sessionTiming(frame({ sandbox: { endsInMs: 90000, idleInMs: 30000 } }), 1000);
    expect(t).toEqual({ endsAt: 91000, idleAt: 31000, ended: undefined });
    expect(sessionTiming(frame({ sandbox: { endsInMs: 0, idleInMs: 0, ended: 'idle' } }), 5)?.ended).toBe('idle');
    expect(sessionTiming(frame({}))).toBeNull();
    expect(sessionTiming(new ArrayBuffer(2))).toBeNull();
  });

  it('formats the countdown as m:ss, rounding up and never below zero', () => {
    expect(clock(1800000)).toBe('30:00');
    expect(clock(299001)).toBe('5:00');
    expect(clock(61000)).toBe('1:01');
    expect(clock(999)).toBe('0:01');
    expect(clock(-5)).toBe('0:00');
  });

  it('does not mistake the countdown frame for a reply to a command', () => {
    const header = (extra: object) => {
      const b = encodeDoc({ v: 1, sa: 'localhost', sp: 0, da: 'localhost', dp: 0, sz: 0, ...extra } as never);
      return b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength) as ArrayBuffer;
    };
    // header-only, addressed to no stream: ignored (this used to throw "Offset is outside the bounds of the DataView")
    expect(streamReply(header({ sandbox: { endsInMs: 1000, idleInMs: 500 } }))).toBeNull();
    // a real answer on stream 3 is returned
    const wire = encodeMsg(3, { ok: 1 });
    const body = new Uint8Array(wire);
    const h = encodeDoc({ v: 1, sa: 'localhost', sp: 0, da: 'localhost', dp: 3, sz: body.length });
    const frame = new Uint8Array(h.length + body.length);
    frame.set(h, 0);
    frame.set(body, h.length);
    expect(streamReply(frame.buffer)).toEqual({ port: 3, doc: { ok: 1 } });
    // the proxy closing a stream is an error
    expect(() => streamReply(header({ v: -1, dp: 3, er: 'gone' }))).toThrow('gone');
  });
});
