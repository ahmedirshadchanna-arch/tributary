import type { Job, Route, Segment, Snapshot, Status } from "./api";

const MB = 1024 * 1024;
const routeNames = ["Direct", "Frankfurt", "Singapore", "Virginia"];

function segments(total: number, fraction: number, n: number): Segment[] {
  const size = total / n;
  return Array.from({ length: n }, (_, i) => {
    const start = Math.round(i * size), end = Math.round((i + 1) * size);
    const wobble = Math.min(1, Math.max(0, fraction * (0.55 + ((i * 7) % 10) / 9)));
    return { start, end, pos: Math.round(start + (end - start) * wobble), route: (i * 3 + (i >> 2)) % 4, active: wobble < 1 };
  });
}

function job(id: number, filename: string, category: string, status: Status, mb: number, frac: number, extra: Partial<Job> = {}): Job {
  const total = Math.round(mb * MB);
  const segs = status === "completed" ? [] : segments(total, frac, 16);
  const done = status === "completed" ? total : segs.reduce((a, s) => a + s.pos - s.start, 0);
  return {
    id, filename, category, status, total, done, segments: segs, dir: `C:\\Users\\you\\Downloads\\Tributary\\${category}`,
    media: false, connections: 16, error: null, resumable: true, created: 1_798_600_000 + id, speed: 0, routes: [],
    link: { url: `https://downloads.example.org/${filename}`, referer: "https://example.org/releases" }, ...extra,
  };
}

const speeds = [11.4, 6.2, 4.1, 2.3].map((v) => v * MB);
const routes: Route[] = routeNames.map((label, index) => ({ index, label, speed: speeds[index], bytes: speeds[index] * 90, connections: 4, state: "ok" }));

const data: Snapshot = {
  bridgeError: null, extensionSeen: false, ytdlp: true, ffmpeg: true,
  settings: {
    downloadDir: "C:\\Users\\you\\Downloads\\Tributary", connections: 16, maxActive: 3, speedLimit: 0, useDirect: true,
    sortIntoFolders: true, confirmStart: true, showWindows: true, bridgePort: 9614, token: "demo-pairing-code",
    proxies: routeNames.slice(1).map((label) => ({ label, url: `socks5h://${label.toLowerCase()}.proxy.example:1080`, enabled: true })),
  },
  jobs: [
    job(1, "aurora-linux-24.2-desktop-amd64.iso", "Programs", "downloading", 5820, 0.58, { speed: 24 * MB, routes }),
    job(2, "field-recordings-2026.zip", "Compressed", "downloading", 1240, 0.22, { speed: 3.1 * MB, routes: routes.slice(0, 2) }),
    job(3, "keynote-full-session.mp4", "Videos", "needs_link", 2210, 0.71, { error: "The download link has expired (HTTP 403)." }),
    job(4, "survey-results.pdf", "Documents", "completed", 18.4, 1),
    job(5, "open-dataset-part1.tar.zst", "Compressed", "paused", 940, 0.35),
    job(6, "build-tools-setup.exe", "Programs", "paused", 310, 0),
  ],
};

export async function demo<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const target = data.jobs.find((j) => j.id === args?.id);
  if (cmd === "snapshot") {
    for (const j of data.jobs) {
      if (j.status !== "downloading") continue;
      for (const s of j.segments) s.pos = Math.min(s.end, s.pos + j.speed / 40);
      j.done = j.segments.reduce((a, s) => a + s.pos - s.start, 0);
    }
    return structuredClone(data) as T;
  }
  if (["show_download", "close_window", "resize_window", "keep_on_top", "inspect", "save_as"].includes(cmd)) return undefined as T;
  if (cmd === "autostart") return true as T;
  if (cmd === "set_autostart") return undefined as T;
  if (cmd === "browsers") return ["Microsoft Edge", "Google Chrome"] as T;
  if (cmd === "setup_browser") return "C:\\Tributary\\extension" as T;
  if (target && cmd === "pause") Object.assign(target, { status: "paused", speed: 0, routes: [] });
  else if (target && cmd === "resume") Object.assign(target, { status: "downloading", speed: 5 * MB, routes, error: null });
  else if (cmd === "remove") data.jobs = data.jobs.filter((j) => j.id !== args?.id);
  else if (cmd === "save_settings") data.settings = args!.settings as Snapshot["settings"];
  else throw "This needs the desktop app. You are looking at the browser preview.";
  return undefined as T;
}
