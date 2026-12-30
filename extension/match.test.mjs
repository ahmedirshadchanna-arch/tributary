import assert from "node:assert/strict";
import { test } from "node:test";
import { classify, isNoise, matches, nameFrom, totalSize, videoSource } from "./match.js";

const h = (o) => Object.entries(o).map(([name, value]) => ({ name, value }));

test("classifies responses", () => {
  assert.equal(classify("https://a/x.m3u8?t=1", h({})), "stream");
  assert.equal(classify("https://a/x", h({ "Content-Type": "application/dash+xml" })), "stream");
  assert.equal(classify("https://a/seg1.ts", h({ "Content-Type": "video/mp2t" })), null);
  assert.equal(classify("https://a/get", h({ "Content-Disposition": "attachment; filename=a.bin" })), "file");
  assert.equal(classify("https://a/a.zip", h({ "Content-Type": "application/zip" })), "file");
  assert.equal(classify("https://a/", h({ "Content-Type": "text/html" })), null);
});

test("reads names and sizes", () => {
  assert.equal(nameFrom('attachment; filename="a b.zip"', "https://x/y"), "a b.zip");
  assert.equal(nameFrom("", "https://x/p/c%20d.iso?k=1"), "c d.iso");
  assert.equal(totalSize(h({ "content-range": "bytes 0-0/500", "content-length": "1" })), 500);
});

test("size decides a replacement when both are known", () => {
  const job = { total: 10, filename: "a.zip", media: false };
  assert.equal(matches(job, { size: 10, filename: "other" }), true);
  assert.equal(matches(job, { size: 11, filename: "a.zip" }), false);
  assert.equal(matches(job, { size: 0, filename: "A.zip" }), true);
});

test("picks what to download for a video", () => {
  const yt = "https://www.youtube.com/watch?v=1";
  assert.deepEqual(videoSource("blob:x", yt, []), { url: yt, media: true });
  assert.deepEqual(videoSource("https://a/b.mp4", "https://a/", []), { url: "https://a/b.mp4", media: false });
  assert.deepEqual(videoSource("blob:x", "https://a/", [{ kind: "stream", url: "https://a/m.m3u8" }]), { url: "https://a/m.m3u8", media: true });
  assert.deepEqual(videoSource("blob:x", "https://a/", []), { url: "https://a/", media: true });
});

test("hides the player's own traffic", () => {
  assert.equal(isNoise("https://www.youtube.com/f.txt", "file", 0, "xmlhttprequest"), true);
  assert.equal(isNoise("https://r1.googlevideo.com/videoplayback", "file", 9e6, "xmlhttprequest"), true);
  assert.equal(isNoise("https://a/setup.exe", "file", 0, "main_frame"), false);
});
