import assert from "node:assert/strict";
import { test } from "node:test";
import { readJson } from "./http.ts";

test("reads JSON whose characters are split between chunks", async () => {
  const bytes = new TextEncoder().encode('{"city":"กรุงเทพ"}');
  const body = new ReadableStream<Uint8Array>({
    start(c) {
      for (const b of bytes) c.enqueue(new Uint8Array([b]));
      c.close();
    },
  });
  assert.deepEqual(await readJson(new Response(body), bytes.length), { city: "กรุงเทพ" });
});

test("an endless answer is given up at the limit and its download ends", async () => {
  let sent = 0;
  let cancelled = false;
  const body = new ReadableStream<Uint8Array>({
    pull(c) {
      sent++;
      c.enqueue(new Uint8Array(1000).fill(32));
    },
    cancel() {
      cancelled = true;
    },
  });
  await assert.rejects(readJson(new Response(body), 10_000), /too large/);
  assert.ok(cancelled && sent < 20, String(sent));
});

test("what is no JSON is refused", async () => {
  await assert.rejects(readJson(new Response("<html>")), SyntaxError);
  await assert.rejects(readJson(new Response(null)));
});
