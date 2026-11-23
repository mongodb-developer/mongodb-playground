// SPDX-License-Identifier: SSPL-1.0
import { describe, expect, it } from 'vitest';
import { CONNECTION, connectionHistory } from './compass';

describe('compass', () => {
  it('saves exactly one connection, in the encoding Compass reads', () => {
    const bytes = Uint8Array.from(atob(connectionHistory()), (c) => c.codePointAt(0) ?? 0);
    const saved = JSON.parse(new TextDecoder().decode(bytes));
    expect(saved).toEqual([CONNECTION]);
  });

  it('points at a made-up host with no credentials, so there is nothing secret to send anywhere', () => {
    const uri = CONNECTION.connectionOptions.connectionString;
    expect(uri).toMatch(/^mongodb:\/\/playground:27017\//);
    expect(uri).not.toMatch(/@/);
  });
});
