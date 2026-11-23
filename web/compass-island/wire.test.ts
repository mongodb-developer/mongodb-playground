// SPDX-License-Identifier: SSPL-1.0
import { describe, expect, it } from 'vitest';
import { decodeReply, encodeMsg } from './wire';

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

  it('rejects a message whose length does not match', () => {
    const b = new Uint8Array(encodeMsg(1, { ping: 1 }));
    expect(() => decodeReply(b.slice(0, b.length - 1).buffer)).toThrow();
  });
});
