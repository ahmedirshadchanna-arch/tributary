import { useCallback, useEffect, useRef, useState } from "react";
import { api, type Job, type Snapshot } from "./api";
import { LinkDialog } from "./Dialogs";
import { active, bytes, percent, statusText, timeLeft } from "./format";
import { Lanes, routeColor } from "./Lanes";

const categories = ["Compressed", "Documents", "Music", "Programs", "Videos", "Other"];
const fullPath = (j: Job) => `${j.dir}\\${j.filename}`;

/** One download in its own window: file info, then progress, then completion. */
export function DownloadWindow({ id, prompt }: { id: number; prompt: boolean }) {
  const [snap, setSnap] = useState<Snapshot | null>(null);
  const [asking, setAsking] = useState(prompt);
  const [error, setError] = useState("");
  const job = snap?.jobs.find((j) => j.id === id);

  const refresh = useCallback(async () => setSnap(await api.snapshot()), []);
  useEffect(() => {
    void refresh();
    const t = setInterval(() => void refresh(), 400);
    return () => clearInterval(t);
  }, [refresh]);

  const run = useCallback(async (action: Promise<unknown>) => {
    try { await action; setError(""); } catch (e) { setError(String(e)); }
    await refresh();
  }, [refresh]);

  const phase = !job ? "gone" : job.status === "completed" ? "done" : asking && job.status === "paused" && !job.done ? "info" : "progress";

  useEffect(() => {
    if (phase === "gone" && snap) void api.closeWindow();
    if (phase === "done") void api.resizeWindow(300);
  }, [phase, snap]);

  useEffect(() => {
    if (!job) return;
    const pct = job.total && job.status !== "completed" ? `${percent(job).toFixed(0)}% ` : "";
    document.title = phase === "info" ? "Download file info" : phase === "done" ? "Download complete" : pct + job.filename;
  }, [job, phase]);

  if (!job || !snap) return <p className="loading">Loading</p>;
  const shared = { job, snap, run, error };
  if (phase === "info") return <FileInfo {...shared} onStart={() => { setAsking(false); void api.keepOnTop(false); void api.resizeWindow(470); }} />;
  if (phase === "done") return <Complete {...shared} />;
  return <Progress {...shared} />;
}

interface Shared { job: Job; snap: Snapshot; run: (a: Promise<unknown>) => Promise<void>; error: string }

function FileInfo({ job, snap, run, error, onStart }: Shared & { onStart: () => void }) {
  const [path, setPath] = useState(fullPath(job));
  const edited = useRef(false);
  const [problem, setProblem] = useState("");
  const [looking, setLooking] = useState(!job.media);

  useEffect(() => {
    api.inspect(job.id).catch((e) => setProblem(String(e))).finally(() => setLooking(false));
  }, [job.id]);
  // The server may know a better name than the address did.
  useEffect(() => { if (!edited.current) setPath(fullPath(job)); }, [job.dir, job.filename]);

  const pick = (category: string) => {
    edited.current = true;
    const name = path.slice(path.lastIndexOf("\\") + 1);
    setPath(`${snap.settings.downloadDir}\\${category}\\${name}`);
  };

  async function accept(start: boolean) {
    try {
      await api.saveAs(job.id, path);
      if (start) { await api.resume(job.id); onStart(); } else await api.closeWindow();
    } catch (e) {
      setProblem(String(e));
    }
  }

  return (
    <form className="dl" onSubmit={(e) => { e.preventDefault(); void accept(true); }}>
      <label className="field">URL<input readOnly value={job.link.url} /></label>
      <label className="field">Category
        <select value={job.category} onChange={(e) => pick(e.target.value)}>
          {categories.map((c) => <option key={c}>{c}</option>)}
        </select>
      </label>
      <label className="field">Save as<input value={path} onChange={(e) => { edited.current = true; setPath(e.target.value); }} /></label>
      <p className="size">
        {looking ? "Getting file size" : job.total ? bytes(job.total) : job.media ? "Size known once the video starts" : "Size unknown"}
      </p>
      {(problem || error) && <p className="error" role="alert">{problem || error}</p>}
      <footer>
        <button type="button" onClick={() => void accept(false)}>Download later</button>
        <button className="primary" autoFocus>Start download</button>
        <button type="button" onClick={() => void run(api.remove(job.id, false))}>Cancel</button>
      </footer>
    </form>
  );
}

function Progress({ job, snap, run, error }: Shared) {
  const [tab, setTab] = useState<"status" | "limit">("status");
  const [details, setDetails] = useState(true);
  const [linking, setLinking] = useState(false);
  const [limit, setLimit] = useState(Math.round(snap.settings.speedLimit / 1024));
  const running = active(job.status);
  const label = (i: number | null) => job.routes.find((r) => r.index === i)?.label ?? "";
  const toggle = () => { setDetails(!details); void api.resizeWindow(details ? 320 : 470); };

  return (
    <div className="dl">
      <div className="tabs" role="tablist">
        <button role="tab" aria-selected={tab === "status"} onClick={() => setTab("status")}>Download status</button>
        <button role="tab" aria-selected={tab === "limit"} onClick={() => setTab("limit")}>Speed limiter</button>
      </div>

      {tab === "status" ? (
        <dl className="facts">
          <dt className="url">{job.link.url}</dt>
          <dt>Status</dt><dd className={`s-${job.status}`}>{job.status === "downloading" ? "Receiving data" : statusText[job.status]}</dd>
          <dt>File size</dt><dd>{job.total ? bytes(job.total) : "Unknown"}</dd>
          <dt>Downloaded</dt><dd>{bytes(job.done)}{job.total ? ` (${percent(job).toFixed(2)}%)` : ""}</dd>
          <dt>Transfer rate</dt><dd>{running ? `${bytes(job.speed)}/s` : ""}</dd>
          <dt>Time left</dt><dd>{timeLeft(job)}</dd>
          <dt>Resume capability</dt><dd>{job.media ? "Yes (yt-dlp)" : job.resumable ? "Yes" : job.done ? "No" : "Checking"}</dd>
        </dl>
      ) : (
        <form className="limit" onSubmit={(e) => {
          e.preventDefault();
          void run(api.saveSettings({ ...snap.settings, speedLimit: Math.max(0, limit) * 1024 }));
        }}>
          <label>Maximum speed, KB/s (0 means no limit)
            <input type="number" min={0} value={limit} onChange={(e) => setLimit(Number(e.target.value))} />
          </label>
          <button>Apply</button>
          <p className="hint">The limit is shared by all downloads.</p>
        </form>
      )}

      <div className="bar" role="progressbar" aria-label="Overall progress" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(percent(job))}>
        <i style={{ width: `${percent(job)}%` }} />
      </div>

      {job.status === "needs_link" && <p className="error" role="alert">The link expired. The browser extension will fetch a new one, or paste it yourself.</p>}
      {job.status === "failed" && <p className="error" role="alert">{job.error}</p>}
      {error && <p className="error" role="alert">{error}</p>}

      <div className="buttons">
        <button onClick={toggle}>{details ? "Hide details" : "Show details"}</button>
        <span className="grow" />
        {(job.status === "needs_link" || job.status === "failed") && <button onClick={() => setLinking(true)}>Refresh address</button>}
        {job.status === "needs_link" && job.link.referer && <button onClick={() => void run(api.openPage(job.id))}>Open source page</button>}
        <button className="primary" onClick={() => void run(running ? api.pause(job.id) : api.resume(job.id))}>{running ? "Pause" : "Start"}</button>
        <button onClick={async () => { if (running) await run(api.pause(job.id)); await api.closeWindow(); }}>Cancel</button>
      </div>

      {details && (
        <>
          <p className="caption">Start positions and download progress by connections</p>
          <Lanes job={job} tall />
          <div className="connections">
            <table>
              <thead><tr><th>N.</th><th>Downloaded</th><th>Info</th></tr></thead>
              <tbody>
                {job.segments.filter((s) => s.active || s.pos < s.end).map((s, n) => (
                  <tr key={s.start}>
                    <td><i style={{ background: routeColor(s.route) }} />{n + 1}</td>
                    <td>{bytes(s.pos - s.start)}</td>
                    <td>{s.active && job.status === "downloading" ? `Receiving data${label(s.route) ? ` via ${label(s.route)}` : ""}` : "Waiting"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            {!job.segments.length && <p className="hint">{job.media ? "yt-dlp manages the connections for video streams." : "No connections yet."}</p>}
          </div>
        </>
      )}
      {linking && <LinkDialog id={job.id} name={job.filename} onClose={() => setLinking(false)} />}
    </div>
  );
}

function Complete({ job, run, error }: Shared) {
  const then = async (a: Promise<unknown>) => {
    try { await a; await api.closeWindow(); } catch (e) { await run(Promise.reject(e)); }
  };
  return (
    <div className="dl">
      <h1>Download complete</h1>
      <p>Downloaded {bytes(job.done)}</p>
      <label className="field">Address<input readOnly value={job.link.url} /></label>
      <label className="field">File saved as<input readOnly value={fullPath(job)} /></label>
      {error && <p className="error" role="alert">{error}</p>}
      <footer>
        <button className="primary" autoFocus onClick={() => void then(api.openFile(job.id))}>Open</button>
        <button onClick={() => void then(api.showInFolder(job.id))}>Open folder</button>
        <button onClick={() => void api.closeWindow()}>Close</button>
      </footer>
    </div>
  );
}
