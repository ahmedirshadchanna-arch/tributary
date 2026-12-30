import { invoke } from "@tauri-apps/api/core";
import { demo } from "./demo";

export type Status = "queued" | "connecting" | "downloading" | "paused" | "needs_link" | "completed" | "failed";
export interface Segment { start: number; end: number; pos: number; route: number | null; active?: boolean }
export interface Route { index: number; label: string; speed: number; bytes: number; connections: number; state: string }
export interface Job {
  id: number; filename: string; dir: string; category: string; media: boolean; connections: number;
  status: Status; error: string | null; total: number | null; done: number; resumable: boolean;
  segments: Segment[]; created: number; speed: number; routes: Route[];
  link: { url: string; referer: string | null };
}
export interface Proxy { label: string; url: string; enabled: boolean }
export interface Settings {
  downloadDir: string; connections: number; maxActive: number; speedLimit: number; useDirect: boolean;
  proxies: Proxy[]; sortIntoFolders: boolean; confirmStart: boolean; showWindows: boolean; bridgePort: number; token: string;
}
export interface Snapshot { jobs: Job[]; settings: Settings; bridgeError: string | null; extensionSeen: boolean; ytdlp: boolean; ffmpeg: boolean }
export interface NewJob {
  url: string; filename?: string; referer?: string; cookie?: string; media: boolean;
  connections?: number; paused: boolean;
}

/** Outside the desktop shell (a plain browser) the app shows sample data. */
export const isDesktop = "__TAURI_INTERNALS__" in window;

const call = <T,>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isDesktop ? invoke<T>(cmd, args) : demo<T>(cmd, args);

export const api = {
  snapshot: () => call<Snapshot>("snapshot"),
  add: (job: NewJob) => call<number>("add", { job }),
  pause: (id: number) => call<void>("pause", { id }),
  resume: (id: number) => call<void>("resume", { id }),
  restart: (id: number) => call<void>("restart", { id }),
  remove: (id: number, deleteFile: boolean) => call<void>("remove", { id, deleteFile }),
  openFile: (id: number) => call<void>("open_file", { id }),
  showInFolder: (id: number) => call<void>("show_in_folder", { id }),
  openPage: (id: number) => call<void>("open_page", { id }),
  replaceLink: (id: number, url: string) => call<void>("replace_link", { id, url }),
  browsers: () => call<string[]>("browsers"),
  setupBrowser: (name: string) => call<string>("setup_browser", { name }),
  showDownload: (id: number) => call<void>("show_download", { id }),
  closeWindow: () => call<void>("close_window"),
  resizeWindow: (height: number) => call<void>("resize_window", { height }),
  keepOnTop: (on: boolean) => call<void>("keep_on_top", { on }),
  inspect: (id: number) => call<void>("inspect", { id }),
  saveAs: (id: number, path: string) => call<void>("save_as", { id, path }),
  autostart: () => call<boolean>("autostart"),
  setAutostart: (on: boolean) => call<void>("set_autostart", { on }),
  saveSettings: (settings: Settings) => call<void>("save_settings", { settings }),
};
