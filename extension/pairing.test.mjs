import assert from "node:assert/strict";
import { test } from "node:test";

// A stand-in for the browser: every API accepts anything, except the parts under test.
const anything = () => new Proxy(function () {}, { get: (_, k) => (k === "then" ? undefined : anything()), apply: () => Promise.resolve() });
const stored = {}, listeners = [], calls = [];
globalThis.chrome = new Proxy({
  storage: { local: { get: async () => ({ ...stored }), set: async (v) => Object.assign(stored, v) }, session: anything() },
  runtime: { id: "x", getURL: (p) => `ext:/${p}`, onInstalled: { addListener: (f) => listeners.push(f) }, onMessage: anything() },
}, { get: (t, k) => t[k] ?? anything() });
globalThis.fetch = async (url, init) => {
  if (url === "ext:/pairing.json") return { json: async () => ({ token: "abc", port: 9700 }) };
  calls.push([url, init.headers["x-tributary-token"]]);
  return { ok: true, status: 200, json: async () => ({ app: "tributary" }) };
};

test("pairs itself from the file the app leaves behind", async () => {
  await import("./background.js");
  for (const f of listeners) f();
  await new Promise((r) => setTimeout(r, 50));
  assert.deepEqual(calls[0], ["http://127.0.0.1:9700/ping", "abc"]);
  assert.equal(stored.token, "abc");
});
