import type { Job, Status } from "./api";

export function bytes(n: number): string {
  if (!n) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.min(units.length - 1, Math.floor(Math.log(n) / Math.log(1024)));
  const v = n / 1024 ** i;
  return `${v >= 100 || i === 0 ? v.toFixed(0) : v.toFixed(1)} ${units[i]}`;
}

export function timeLeft(j: Job): string {
  if (j.status !== "downloading" || !j.total || j.speed < 1) return "";
  const s = Math.max(0, Math.round((j.total - j.done) / j.speed));
  if (s < 60) return `${s} s`;
  if (s < 3600) return `${Math.floor(s / 60)} min ${s % 60} s`;
  return `${Math.floor(s / 3600)} h ${Math.floor((s % 3600) / 60)} min`;
}

export const percent = (j: Job) => (j.status === "completed" ? 100 : j.total ? Math.min(100, (j.done / j.total) * 100) : 0);

export const statusText: Record<Status, string> = {
  queued: "Waiting", connecting: "Connecting", downloading: "Downloading", paused: "Paused",
  needs_link: "Link expired", completed: "Done", failed: "Failed",
};

export const active = (s: Status) => s === "downloading" || s === "connecting" || s === "queued";
