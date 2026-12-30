import { useCallback, useEffect, useMemo, useState } from "react";
import { api, isDesktop, type Job, type Snapshot } from "./api";
import { AddDialog, BrowserDialog, LinkDialog, SettingsDialog } from "./Dialogs";
import { active, bytes, percent, statusText, timeLeft } from "./format";
import { Icon, type IconName } from "./icons";

const categories = ["Compressed", "Documents", "Music", "Programs", "Videos", "Other"];
const filters: Record<string, (j: Job) => boolean> = {
  "All downloads": () => true,
  Unfinished: (j) => j.status !== "completed",
  Finished: (j) => j.status === "completed",
  "Needs attention": (j) => j.status === "needs_link" || j.status === "failed",
};
const stopped = (j: Job) => j.status === "paused" || j.status === "failed" || j.status === "needs_link";

function statusCell(j: Job) {
  if (j.status === "completed") return "Complete";
  if (j.status === "downloading") return j.total ? `${percent(j).toFixed(2)}%` : "Receiving";
  if (j.status === "paused" && j.done && j.total) return `Paused ${percent(j).toFixed(0)}%`;
  return statusText[j.status];
}

export default function App() {
  const [snap, setSnap] = useState<Snapshot | null>(null);
  const [filter, setFilter] = useState("All downloads");
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<number | null>(null);
  const [adding, setAdding] = useState<string | null>(null);
  const [linking, setLinking] = useState<Job | null>(null);
  const [settings, setSettings] = useState(false);
  const [removing, setRemoving] = useState<Job | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const [message, setMessage] = useState("");
  // Offered when the app opens, until a browser has connected once.
  const [browser, setBrowser] = useState(() => !localStorage.getItem("browserReady"));

  const refresh = useCallback(async () => setSnap(await api.snapshot()), []);
  useEffect(() => {
    void refresh();
    const t = setInterval(() => void refresh(), 500);
    return () => clearInterval(t);
  }, [refresh]);

  const run = useCallback(async (action: Promise<unknown>) => {
    try { await action; setMessage(""); } catch (e) { setMessage(String(e)); }
    await refresh();
  }, [refresh]);

  const jobs = useMemo(() => {
    const match = filters[filter] ?? ((j: Job) => j.category === filter);
    return (snap?.jobs ?? []).filter((j) => match(j) && j.filename.toLowerCase().includes(query.toLowerCase())).reverse();
  }, [snap, filter, query]);

  const job = jobs.find((j) => j.id === selected);
  const speed = snap?.jobs.reduce((a, j) => a + j.speed, 0) ?? 0;

  useEffect(() => { if (snap?.extensionSeen) localStorage.setItem("browserReady", "1"); }, [snap?.extensionSeen]);

  const open = useCallback((j: Job) => void run(api.showDownload(j.id)), [run]);
  const resume = useCallback((j: Job) => void run(api.resume(j.id).then(() => api.showDownload(j.id))), [run]);

  useEffect(() => {
    const busy = () => document.querySelector("dialog[open]") || /INPUT|TEXTAREA|SELECT/.test(document.activeElement?.tagName ?? "");
    const paste = (e: ClipboardEvent) => {
      const text = e.clipboardData?.getData("text") ?? "";
      if (!busy() && /^https?:\/\//i.test(text.trim())) setAdding(text.trim());
    };
    const key = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.key.toLowerCase() === "n") { e.preventDefault(); setAdding(""); }
      if (e.key === "Escape") setMenu(null);
      if (busy()) return;
      if (e.key === "Delete" && job) setRemoving(job);
      if (e.key === "Enter" && job && !(document.activeElement instanceof HTMLButtonElement)) open(job);
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const i = job ? jobs.indexOf(job) + (e.key === "ArrowDown" ? 1 : -1) : 0;
        if (jobs[i]) setSelected(jobs[i].id);
      }
    };
    const dismiss = () => setMenu(null);
    window.addEventListener("paste", paste);
    window.addEventListener("keydown", key);
    window.addEventListener("click", dismiss);
    return () => {
      window.removeEventListener("paste", paste);
      window.removeEventListener("keydown", key);
      window.removeEventListener("click", dismiss);
    };
  }, [job, jobs, open]);

  if (!snap) return <p className="loading">Loading your downloads</p>;

  const count = (f: (j: Job) => boolean) => snap.jobs.filter(f).length;
  const nav = (name: string, n: number, child?: boolean) => (
    <button key={name} className={`${filter === name ? "on" : ""}${child ? " child" : ""}`} aria-pressed={filter === name} onClick={() => setFilter(name)}>
      {child && <Icon name="folder" />}<span>{name}</span>{n > 0 && <small>{n}</small>}
    </button>
  );
  const tool = (icon: IconName, label: string, act: () => void, enabled = true) => (
    <button className="tool" disabled={!enabled} onClick={act}><Icon name={icon} />{label}</button>
  );
  const each = (list: Job[], f: (id: number) => Promise<unknown>) => void run(Promise.all(list.map((j) => f(j.id))));

  return (
    <div className="app">
      <header className="toolbar">
        {tool("plus", "Add URL", () => setAdding(""))}
        {tool("play", "Resume", () => job && resume(job), !!job && stopped(job))}
        {tool("pause", "Stop", () => job && void run(api.pause(job.id)), !!job && active(job.status))}
        {tool("stop", "Stop all", () => each(snap.jobs.filter((j) => active(j.status)), api.pause), count((j) => active(j.status)) > 0)}
        {tool("play", "Resume all", () => each(snap.jobs.filter(stopped), api.resume), count(stopped) > 0)}
        {tool("trash", "Delete", () => job && setRemoving(job), !!job)}
        {tool("broom", "Delete completed", () => each(snap.jobs.filter((j) => j.status === "completed"), (id) => api.remove(id, false)), count((j) => j.status === "completed") > 0)}
        {tool("settings", "Options", () => setSettings(true))}
        <label className="search">
          <Icon name="search" />
          <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Find a file" aria-label="Find a file" />
        </label>
      </header>

      <nav aria-label="Categories">
        <h2>Categories</h2>
        {nav("All downloads", count(() => true))}
        {categories.map((c) => nav(c, count((j) => j.category === c), true))}
        {["Unfinished", "Finished", "Needs attention"].map((n) => nav(n, count(filters[n])))}
      </nav>

      <main>
        {(message || snap.bridgeError || !isDesktop) && (
          <p className="banner" role="status">
            {message || snap.bridgeError || "Browser preview with sample data. Downloads happen in the desktop app."}
            {message && <button className="ghost" onClick={() => setMessage("")} aria-label="Dismiss"><Icon name="close" /></button>}
          </p>
        )}
        <table className="list">
          <thead>
            <tr><th>File name</th><th>Size</th><th>Status</th><th>Time left</th><th>Transfer rate</th><th>Date added</th></tr>
          </thead>
          <tbody>
            {jobs.map((j) => (
              <tr key={j.id} className={j.id === selected ? "on" : ""} aria-selected={j.id === selected} tabIndex={0}
                onClick={() => setSelected(j.id)} onFocus={() => setSelected(j.id)} onDoubleClick={() => open(j)}
                onContextMenu={(e) => { e.preventDefault(); setSelected(j.id); setMenu({ x: Math.min(e.clientX, innerWidth - 210), y: Math.min(e.clientY, innerHeight - 250) }); }}>
                <td title={j.filename}>
                  {j.filename}
                  {j.status !== "completed" && <span className="mini"><i style={{ width: `${percent(j)}%` }} /></span>}
                </td>
                <td>{j.total ? bytes(j.total) : j.done ? bytes(j.done) : ""}</td>
                <td className={`s-${j.status}`}>{statusCell(j)}</td>
                <td>{timeLeft(j)}</td>
                <td>{j.speed ? `${bytes(j.speed)}/s` : ""}</td>
                <td>{new Date(j.created * 1000).toLocaleDateString(undefined, { month: "short", day: "2-digit", year: "numeric" })}</td>
              </tr>
            ))}
          </tbody>
        </table>
        {jobs.length === 0 && (
          <div className="empty">
            <h2>{snap.jobs.length ? "Nothing matches this view" : "Nothing downloading yet"}</h2>
            <p>{snap.jobs.length ? "Pick another category or clear the search." : "Click a download in your browser, or copy a link and press Ctrl+V here."}</p>
          </div>
        )}
      </main>

      <footer className="statusbar">
        <span>{count(() => true)} downloads</span>
        <span>{count((j) => active(j.status))} active</span>
        <span>{bytes(speed)}/s</span>
        <span>{snap.settings.speedLimit ? `Limited to ${bytes(snap.settings.speedLimit)}/s` : "No speed limit"}</span>
        {(!snap.ytdlp || !snap.ffmpeg) && <span className="warn">{!snap.ytdlp ? "yt-dlp" : "ffmpeg"} not found, video streams will fail</span>}
      </footer>

      {menu && job && (
        <ul className="context" style={{ left: menu.x, top: menu.y }} role="menu">
          {([
            ["Open", () => void run(api.openFile(job.id)), job.status === "completed"],
            ["Open folder", () => void run(api.showInFolder(job.id)), true],
            ["Show download window", () => open(job), true],
            ["Resume", () => resume(job), stopped(job)],
            ["Stop", () => void run(api.pause(job.id)), active(job.status)],
            ["Redownload", () => void run(api.restart(job.id).then(() => api.showDownload(job.id))), !active(job.status)],
            ["Refresh download address", () => setLinking(job), job.status !== "completed" && !active(job.status)],
            ["Remove", () => setRemoving(job), true],
          ] as [string, () => void, boolean][]).map(([label, act, on]) => (
            <li key={label} role="none"><button role="menuitem" disabled={!on} onClick={() => { setMenu(null); act(); }}>{label}</button></li>
          ))}
        </ul>
      )}

      {adding !== null && <AddDialog initial={adding} connections={snap.settings.connections} onClose={() => { setAdding(null); void refresh(); }} />}
      {browser && <BrowserDialog connected={snap.extensionSeen} onClose={() => setBrowser(false)} />}
      {linking && <LinkDialog id={linking.id} name={linking.filename} onClose={() => setLinking(null)} />}
      {settings && <SettingsDialog value={snap.settings} onClose={() => setSettings(false)} onBrowser={() => { setSettings(false); setBrowser(true); }} />}
      {removing && (
        <div className="confirm" role="alertdialog" aria-label="Remove download">
          <p>Remove <strong>{removing.filename}</strong>?{removing.status !== "completed" && " The partly downloaded data is deleted."}</p>
          <button onClick={() => setRemoving(null)} autoFocus>Keep</button>
          <button className="primary" onClick={() => { void run(api.remove(removing.id, false)); setRemoving(null); }}>
            {removing.status === "completed" ? "Remove, keep file" : "Remove"}
          </button>
          {removing.status === "completed" && (
            <button onClick={() => { void run(api.remove(removing.id, true)); setRemoving(null); }}>Delete file too</button>
          )}
        </div>
      )}
    </div>
  );
}
