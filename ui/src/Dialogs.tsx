import { useEffect, useRef, useState, type ReactNode } from "react";
import { api, type Settings } from "./api";
import { Icon } from "./icons";

function Dialog({ title, onClose, children }: { title: string; onClose: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => { if (!ref.current?.open) ref.current?.showModal(); }, []);
  return (
    <dialog ref={ref} onClose={onClose} aria-label={title}>
      <header>
        <h2>{title}</h2>
        <button className="ghost" onClick={onClose} aria-label="Close"><Icon name="close" /></button>
      </header>
      {children}
    </dialog>
  );
}

export function AddDialog({ initial, connections, onClose }: { initial: string; connections: number; onClose: () => void }) {
  const [url, setUrl] = useState(initial);
  const [filename, setFilename] = useState("");
  const [referer, setReferer] = useState("");
  const [cookie, setCookie] = useState("");
  const [count, setCount] = useState(connections);
  const [media, setMedia] = useState(false);
  const [error, setError] = useState("");

  async function submit(paused: boolean) {
    const urls = url.split(/\s+/).filter(Boolean);
    if (!urls.length) return setError("Paste at least one address.");
    try {
      for (const u of urls) {
        await api.add({
          url: u, media, paused, connections: count,
          filename: urls.length === 1 && filename ? filename : undefined,
          referer: referer || undefined, cookie: cookie || undefined,
        });
      }
      onClose();
    } catch (e) {
      setError(String(e));
    }
  }

  return (
    <Dialog title="Add downloads" onClose={onClose}>
      <form onSubmit={(e) => { e.preventDefault(); void submit(false); }}>
        <label>Addresses, one per line
          <textarea autoFocus rows={3} value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://" />
        </label>
        <div className="row">
          <label className="grow">Save as
            <input value={filename} onChange={(e) => setFilename(e.target.value)} placeholder="Use the server's name" />
          </label>
          <label>Connections
            <input type="number" min={1} max={32} value={count} onChange={(e) => setCount(Number(e.target.value))} />
          </label>
        </div>
        <label className="check">
          <input type="checkbox" checked={media} onChange={(e) => setMedia(e.target.checked)} />
          This is a video page or stream (uses yt-dlp)
        </label>
        <details>
          <summary>Sign-in details</summary>
          <label>Page the link came from
            <input value={referer} onChange={(e) => setReferer(e.target.value)} placeholder="https://" />
          </label>
          <label>Cookie header
            <input value={cookie} onChange={(e) => setCookie(e.target.value)} />
          </label>
        </details>
        {error && <p className="error" role="alert">{error}</p>}
        <footer>
          <button type="button" onClick={() => void submit(true)}>Add without starting</button>
          <button className="primary">Start download</button>
        </footer>
      </form>
    </Dialog>
  );
}

export function BrowserDialog({ connected, onClose }: { connected: boolean; onClose: () => void }) {
  const [list, setList] = useState<string[] | null>(null);
  const [folder, setFolder] = useState("");
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => { api.browsers().then(setList, (e) => setError(String(e))); }, []);
  return (
    <Dialog title="Connect your browser" onClose={onClose}>
      <div className="body">
        {connected ? (
          <p role="status"><strong>Connected.</strong> Downloads you click in the browser now come here.</p>
        ) : (
          <p>The extension catches downloads and video streams. Browsers ask you to add it yourself, once.</p>
        )}
        {list?.length === 0 && <p>No supported browser was found. Edge, Chrome, Brave, Vivaldi and Opera work.</p>}
        <div className="actions">
          {list?.map((name) => (
            <button key={name} onClick={async () => {
              try { setFolder(await api.setupBrowser(name)); setCopied(false); setError(""); }
              catch (e) { setError(String(e)); }
            }}>Set up {name}</button>
          ))}
        </div>
        {folder && (
          <>
            <ol>
              <li>On the extensions page, turn on <strong>Developer mode</strong>.</li>
              <li>Click <strong>Load unpacked</strong> and choose this folder.</li>
            </ol>
            <div className="row">
              <code className="grow">{folder}</code>
              <button onClick={() => { void navigator.clipboard.writeText(folder); setCopied(true); }}>{copied ? "Copied" : "Copy"}</button>
            </div>
            <p className="hint">Pairing is automatic. If the extensions page did not open, type edge://extensions or chrome://extensions in the address bar.</p>
          </>
        )}
        {error && <p className="error" role="alert">{error}</p>}
        <footer className="actions"><button className="primary" onClick={onClose}>{connected ? "Done" : "Later"}</button></footer>
      </div>
    </Dialog>
  );
}

export function LinkDialog({ id, name, onClose }: { id: number; name: string; onClose: () => void }) {
  const [url, setUrl] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  return (
    <Dialog title="Paste a new link" onClose={onClose}>
      <form onSubmit={async (e) => {
        e.preventDefault();
        setBusy(true);
        try { await api.replaceLink(id, url.trim()); onClose(); }
        catch (x) { setError(String(x)); setBusy(false); }
      }}>
        <p>{name} keeps what it has already downloaded. The new link is checked against it first.</p>
        <label>New address<input autoFocus value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://" /></label>
        {error && <p className="error" role="alert">{error}</p>}
        <footer><button className="primary" disabled={busy || !url.trim()}>{busy ? "Checking" : "Use this link"}</button></footer>
      </form>
    </Dialog>
  );
}

export function SettingsDialog({ value, onClose, onBrowser }: { value: Settings; onClose: () => void; onBrowser: () => void }) {
  const [s, setS] = useState(value);
  const [error, setError] = useState("");
  const [copied, setCopied] = useState(false);
  const [startup, setStartup] = useState<boolean | null>(null);
  useEffect(() => { api.autostart().then(setStartup, () => setStartup(null)); }, []);
  const set = <K extends keyof Settings>(k: K, v: Settings[K]) => setS((p) => ({ ...p, [k]: v }));
  const proxy = (i: number, patch: object) => set("proxies", s.proxies.map((p, n) => (n === i ? { ...p, ...patch } : p)));
  return (
    <Dialog title="Settings" onClose={onClose}>
      <form onSubmit={async (e) => {
        e.preventDefault();
        try { await api.saveSettings(s); onClose(); } catch (x) { setError(String(x)); }
      }}>
        <label>Download folder<input value={s.downloadDir} onChange={(e) => set("downloadDir", e.target.value)} /></label>
        <label className="check">
          <input type="checkbox" checked={s.sortIntoFolders} onChange={(e) => set("sortIntoFolders", e.target.checked)} />
          Sort into Compressed, Videos, Programs and Documents folders
        </label>
        {startup !== null && (
          <label className="check">
            {/* Applies at once: it is a Windows setting, not part of the saved form. */}
            <input type="checkbox" checked={startup} onChange={async (e) => {
              const on = e.target.checked;
              try { await api.setAutostart(on); setStartup(on); setError(""); } catch (x) { setError(String(x)); }
            }} />
            Start with Windows, hidden in the tray
          </label>
        )}
        <label className="check">
          <input type="checkbox" checked={s.confirmStart} onChange={(e) => set("confirmStart", e.target.checked)} />
          Ask before starting downloads from the browser
        </label>
        <label className="check">
          <input type="checkbox" checked={s.showWindows} onChange={(e) => set("showWindows", e.target.checked)} />
          Show progress and completion windows
        </label>
        <div className="row">
          <label className="grow">Connections per file
            <input type="number" min={1} max={32} value={s.connections} onChange={(e) => set("connections", Number(e.target.value))} />
          </label>
          <label className="grow">Files at once
            <input type="number" min={1} max={10} value={s.maxActive} onChange={(e) => set("maxActive", Number(e.target.value))} />
          </label>
          <label className="grow">Speed limit, KB/s
            <input type="number" min={0} value={Math.round(s.speedLimit / 1024)} onChange={(e) => set("speedLimit", Math.max(0, Number(e.target.value)) * 1024)} />
          </label>
        </div>
        <fieldset>
          <legend>Routes</legend>
          <label className="check">
            <input type="checkbox" checked={s.useDirect} onChange={(e) => set("useDirect", e.target.checked)} />
            Direct connection
          </label>
          {s.proxies.map((p, i) => (
            <div className="row proxy" key={i}>
              <input type="checkbox" checked={p.enabled} aria-label={`Use proxy ${i + 1}`} onChange={(e) => proxy(i, { enabled: e.target.checked })} />
              <input className="name" value={p.label} placeholder="Name" aria-label="Proxy name" onChange={(e) => proxy(i, { label: e.target.value })} />
              <input className="grow" value={p.url} placeholder="socks5h://user:password@host:1080" aria-label="Proxy address" onChange={(e) => proxy(i, { url: e.target.value })} />
              <button type="button" className="ghost" aria-label="Remove proxy" onClick={() => set("proxies", s.proxies.filter((_, n) => n !== i))}><Icon name="trash" /></button>
            </div>
          ))}
          <button type="button" onClick={() => set("proxies", [...s.proxies, { label: "", url: "", enabled: true }])}><Icon name="plus" />Add proxy</button>
          <p className="hint">Use proxies you own or pay for. Whoever runs one can see which sites you download from. Cookies are never sent through a proxy over plain http.</p>
        </fieldset>
        <fieldset>
          <legend>Browser extension</legend>
          <button type="button" onClick={onBrowser}>Set up a browser</button>
          <div className="row">
            <code className="grow">{s.token}</code>
            <button type="button" onClick={() => { void navigator.clipboard.writeText(s.token); setCopied(true); }}>{copied ? "Copied" : "Copy code"}</button>
          </div>
          <p className="hint">Paste this pairing code into the Tributary extension once. It listens on port {s.bridgePort}.</p>
        </fieldset>
        {error && <p className="error" role="alert">{error}</p>}
        <footer><button className="primary">Save settings</button></footer>
      </form>
    </Dialog>
  );
}
