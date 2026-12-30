// A "Download video" button on the corner of the video you are looking at.
(() => {
  const host = document.createElement("div");
  host.style.cssText = "position:fixed;z-index:2147483647;display:none;top:0;left:0;";
  const root = host.attachShadow({ mode: "closed" });
  const style = document.createElement("style");
  style.textContent = `
    .bar { display: flex; gap: 1px; font: 600 13px/1 "Segoe UI", sans-serif; box-shadow: 0 4px 14px rgba(0,0,0,.45); border-radius: 7px; overflow: hidden; }
    button { all: unset; cursor: pointer; background: #2b50d8; color: #fff; padding: 9px 12px; }
    button:hover, button:focus-visible { background: #1f3fb5; }
    menu { margin: 4px 0 0; padding: 4px; list-style: none; background: #19213a; border-radius: 7px; min-width: 170px; box-shadow: 0 8px 24px rgba(0,0,0,.5); }
    menu[hidden] { display: none; }
    menu button { display: block; background: none; padding: 9px 10px; border-radius: 5px; font: 13px "Segoe UI", sans-serif; }
    menu button:hover, menu button:focus-visible { background: #2b50d8; }
    .wrap { display: flex; flex-direction: column; align-items: flex-end; }`;

  const el = (tag, text, parent) => {
    const e = document.createElement(tag);
    e.textContent = text;
    parent.append(e);
    return e;
  };
  const wrap = document.createElement("div");
  wrap.className = "wrap";
  root.append(style, wrap);
  const bar = el("div", "", wrap);
  bar.className = "bar";
  const main = el("button", "⬇ Download video", bar);
  const close = el("button", "✕", bar);
  close.title = "Hide on this page";
  close.setAttribute("aria-label", "Hide the download button");
  const menu = el("menu", "", wrap);
  menu.hidden = true;

  const label = "⬇ Download video";
  let video = null, dismissed = false, enabled = true, resetting;

  const choose = async (quality) => {
    menu.hidden = true;
    main.textContent = "Sending…";
    let reply;
    try {
      reply = await chrome.runtime.sendMessage({ type: "video", src: video?.currentSrc ?? "", quality });
    } catch {
      reply = { ok: false, error: "Reload this page and try again." };
    }
    main.textContent = reply?.ok ? "✓ Sent to Tributary" : /not running/i.test(reply?.error) ? "Start Tributary first" : reply?.error || "Could not send";
    clearTimeout(resetting);
    resetting = setTimeout(() => (main.textContent = label), 4000);
  };

  for (const [quality, text] of [["", "Best quality"], ["1080", "1080p"], ["720", "720p"], ["480", "480p"], ["audio", "Audio only (M4A)"]]) {
    el("button", text, el("li", "", menu)).addEventListener("click", () => choose(quality));
  }
  main.addEventListener("click", () => {
    // A plain video file has one quality, so there is nothing to choose.
    const src = video?.currentSrc ?? "";
    if (/^https?:/i.test(src) && !/\.(m3u8|mpd)([?#]|$)/i.test(src)) void choose("");
    else menu.hidden = !menu.hidden;
  });
  close.addEventListener("click", () => { dismissed = true; host.style.display = "none"; });
  // Keep clicks here from reaching the player underneath.
  for (const type of ["click", "mousedown", "mouseup", "dblclick", "pointerdown", "keydown"]) {
    host.addEventListener(type, (e) => e.stopPropagation());
  }

  /** The biggest video on screen that is large enough to be worth a button. */
  function largest() {
    let best = null, area = 0;
    for (const v of document.querySelectorAll("video")) {
      const r = v.getBoundingClientRect();
      const seen = Math.max(0, Math.min(r.right, innerWidth) - Math.max(r.left, 0)) * Math.max(0, Math.min(r.bottom, innerHeight) - Math.max(r.top, 0));
      if (r.width >= 240 && r.height >= 135 && seen > area && v.currentSrc) [best, area] = [v, seen];
    }
    return best;
  }

  function place() {
    video = enabled && !dismissed ? largest() : null;
    if (!video) {
      host.style.display = "none";
      return;
    }
    // A fullscreen element hides everything outside it.
    const parent = document.fullscreenElement && document.fullscreenElement.tagName !== "VIDEO" ? document.fullscreenElement : document.documentElement;
    if (host.parentNode !== parent) parent.append(host);
    const r = video.getBoundingClientRect();
    host.style.display = "block";
    host.style.left = `${Math.max(4, Math.min(r.right, innerWidth) - host.offsetWidth - 10)}px`;
    host.style.top = `${Math.max(4, r.top + 10)}px`;
  }

  chrome.storage?.local.get("videoButton").then((v) => { enabled = v.videoButton ?? true; place(); });
  chrome.storage?.onChanged.addListener((c) => { if (c.videoButton) { enabled = c.videoButton.newValue; place(); } });
  addEventListener("scroll", place, { passive: true, capture: true });
  addEventListener("resize", place, { passive: true });
  setInterval(place, 700);
})();
