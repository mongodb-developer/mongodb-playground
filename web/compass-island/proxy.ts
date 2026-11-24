// SPDX-License-Identifier: SSPL-1.0
//
// Talks to the MongoDB Compass Online proxy over a WebSocket, in the tunnel framing and wire protocol the Compass web client
// uses, to prove the path works end to end: handshake, ping, and a collection listing on the session's own database.
// The connection string is never involved: the browser only ever sees the proxy's answers.

import { decodeFrame, decodeReply, encodeFrame, encodeMsg, type Bsonish } from './wire';

export interface ProxyStatus {
  wireVersion: number;
  ping: boolean;
  collections: number;
  /** What the proxy says when asked for a command it does not allow (proves the filter is in the path). */
  refused: string;
}

// The page's own check must not be mistaken for the Compass session (compass.ts wraps WebSocket to watch the session).
const NativeWebSocket = window.WebSocket;

export const wsUrl = () => `${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/api/v1/compass/ws`;

type Doc = { [k: string]: Bsonish };

/** Send each command and resolve with the replies in order. */
function exchange(url: string, commands: Record<string, string | number>[], timeoutMs: number): Promise<Doc[]> {
  return new Promise((resolve, reject) => {
    // ?probe: this check is not a sandbox session, so the server neither keeps nor counts it
    const ws = new NativeWebSocket(`${url}?probe=1`);
    ws.binaryType = 'arraybuffer';
    const replies = new Map<number, Doc>(); // by stream port (one stream per command)
    const timer = setTimeout(() => {
      ws.close();
      reject(new Error('no answer from the proxy'));
    }, timeoutMs);
    ws.onopen = () => commands.forEach((c, i) => ws.send(encodeFrame(i + 1, encodeMsg(i + 1, c))));
    ws.onerror = () => {
      clearTimeout(timer);
      reject(new Error('could not open the proxy connection'));
    };
    ws.onmessage = (e) => {
      try {
        const { port, error, payload } = decodeFrame(e.data as ArrayBuffer);
        if (error) throw new Error(error);
        replies.set(port, decodeReply(payload).doc);
        if (replies.size === commands.length) {
          clearTimeout(timer);
          ws.close();
          resolve(commands.map((_, i) => replies.get(i + 1)!));
        }
      } catch (err) {
        clearTimeout(timer);
        ws.close();
        reject(err);
      }
    };
    ws.onclose = () => {
      clearTimeout(timer);
      if (replies.size < commands.length) reject(new Error('the proxy closed the connection'));
    };
  });
}

export async function checkProxy(url = wsUrl(), timeoutMs = 8000): Promise<ProxyStatus> {
  const [hello, ping, list, refused] = await exchange(
    url,
    [
      { hello: 1, $db: 'admin' },
      { ping: 1, $db: 'admin' },
      { listCollections: 1, $db: 'playground' },
      { dropDatabase: 1, $db: 'playground' },
    ],
    timeoutMs,
  );
  const cursor = list.cursor as Doc | undefined;
  return {
    wireVersion: Number(hello.maxWireVersion ?? 0),
    ping: ping.ok === 1,
    collections: Array.isArray(cursor?.firstBatch) ? cursor.firstBatch.length : 0,
    refused: String(refused.errmsg ?? ''),
  };
}
