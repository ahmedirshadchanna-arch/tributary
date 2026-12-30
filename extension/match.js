// Pure helpers, kept apart from browser APIs so they can be tested with Node.

const FILE_TYPES = /^(application\/(octet-stream|zip|x-7z-compressed|x-rar-compressed|vnd\.rar|gzip|x-iso9660-image|x-msdownload|x-msi|pdf)|video\/|audio\/)/i;

export const header = (headers, name) => headers?.find((h) => h.name.toLowerCase() === name)?.value ?? "";

export function nameFrom(disposition, url) {
  const star = /filename\*=[^']*'[^']*'([^;]+)/i.exec(disposition);
  const plain = /filename="?([^";]+)"?/i.exec(disposition);
  let name = star?.[1] ?? plain?.[1];
  if (!name) {
    try { name = new URL(url).pathname.split("/").filter(Boolean).pop(); } catch { name = ""; }
  }
  try { return decodeURIComponent(name ?? "").trim(); } catch { return (name ?? "").trim(); }
}

/** What a response looks like: a stream manifest, a downloadable file, or neither. */
export function classify(url, headers) {
  const type = header(headers, "content-type").split(";")[0].trim();
  const disposition = header(headers, "content-disposition");
  const path = url.split(/[?#]/)[0].toLowerCase();
  if (/\.(m3u8|mpd)$/.test(path) || /mpegurl|dash\+xml/i.test(type)) return "stream";
  if (/\.(ts|m4s)$/.test(path) || /mp2t|iso\.segment/i.test(type)) return null; // pieces of a stream
  if (/^\s*attachment/i.test(disposition)) return "file";
  return FILE_TYPES.test(type) ? "file" : null;
}

export function totalSize(headers) {
  const range = /\/(\d+)\s*$/.exec(header(headers, "content-range"));
  return Number(range?.[1] ?? header(headers, "content-length")) || 0;
}

/** Whether a newly seen address could replace the expired one of `job`. The app verifies the bytes. */
export function matches(job, found) {
  if (job.media) return found.kind === "stream";
  if (job.total && found.size) return job.total === found.size;
  return Boolean(found.filename) && found.filename.toLowerCase() === job.filename.toLowerCase();
}

/** Sites whose own page is what yt-dlp understands, not the pieces the player fetches. */
const PAGE_SITES = /(^|\.)(youtube\.com|youtu\.be|vimeo\.com|dailymotion\.com|twitch\.tv|facebook\.com|instagram\.com|tiktok\.com|x\.com|twitter\.com|reddit\.com)$/i;

/** Responses that are the player's own traffic, not something a person would save. */
export function isNoise(url, kind, size, type) {
  if (/(^|\.)googlevideo\.com$/i.test(new URL(url).hostname)) return true;
  return kind === "file" && type === "xmlhttprequest" && size < 1048576;
}

/** What to hand the app when the button on a video is pressed. */
export function videoSource(src, page, found) {
  if (PAGE_SITES.test(new URL(page).hostname)) return { url: page, media: true };
  if (/^https?:/i.test(src) && !/\.(m3u8|mpd)([?#]|$)/i.test(src)) return { url: src, media: false };
  const stream = found.find((f) => f.kind === "stream");
  return { url: stream?.url ?? (/^https?:/i.test(src) ? src : page), media: true };
}
