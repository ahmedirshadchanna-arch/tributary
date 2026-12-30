import { classify, header, isNoise, matches, nameFrom, totalSize, videoSource } from "./match.js";

const DEFAULTS = { token: "", port: 9614, capture: true, autoRefresh: true };
async function config() {
  const saved = { ...DEFAULTS, ...(await chrome.storage.local.get(Object.keys(DEFAULTS))) };
  if (saved.token) return saved;
  // The app's browser setup leaves the pairing code next to the extension.
  try {
    const { token, port } = await (await fetch(chrome.runtime.getURL("pairing.json"))).json();
    await chrome.storage.local.set({ token, port });
    return { ...saved, token, port };
  } catch {
    return saved;
  }
}

// Say hello as soon as the extension is added, so the app can show it is connected.
chrome.runtime.onInstalled.addListener(() => app("/ping").catch(() => {}));

async function app(path, body) {
  const { token, port } = await config();
  if (!token) throw new Error("Add the pairing code from the app first.");
  let response;
  try {
    response = await fetch(`http://127.0.0.1:${port}${path}`, {
      method: body ? "POST" : "GET",
      headers: { "x-tributary-token": token, ...(body && { "content-type": "application/json" }) },
      body: body && JSON.stringify(body),
      signal: AbortSignal.timeout(20000),
    });
  } catch {
    throw new Error("The Tributary app is not running.");
  }
  if (!response.ok) throw new Error((await response.text()) || `The app answered ${response.status}.`);
  return response.status === 204 ? null : response.json();
}

// Request details are needed to repeat a POST; kept briefly and only in memory.
const requests = new Map();
const remember = (url, patch) => {
  requests.set(url, { ...requests.get(url), ...patch });
  if (requests.size > 200) requests.delete(requests.keys().next().value);
};

chrome.webRequest.onBeforeRequest.addListener((d) => {
  if (d.method !== "POST" || d.type === "xmlhttprequest") return;
  const form = d.requestBody?.formData;
  if (!form) return;
  const body = new URLSearchParams();
  for (const [key, values] of Object.entries(form)) for (const v of values) body.append(key, v);
  remember(d.url, { method: "POST", body: body.toString(), contentType: "application/x-www-form-urlencoded" });
}, { urls: ["<all_urls>"], types: ["main_frame", "sub_frame"] }, ["requestBody"]);

chrome.webRequest.onBeforeSendHeaders.addListener((d) => {
  remember(d.url, { referer: header(d.requestHeaders, "referer") || undefined });
}, { urls: ["<all_urls>"] }, ["requestHeaders", "extraHeaders"]);

/** Everything the app needs to repeat the browser's request. */
async function context(url, page, extra = {}) {
  const seen = requests.get(url) ?? {};
  const cookies = await chrome.cookies.getAll({ url }).catch(() => []);
  return {
    url,
    referer: seen.referer || page || undefined,
    userAgent: navigator.userAgent,
    cookie: cookies.map((c) => `${c.name}=${c.value}`).join("; ") || undefined,
    method: seen.method,
    body: seen.body,
    contentType: seen.contentType,
    ...extra,
  };
}

async function note(text) {
  await chrome.storage.session.set({ lastMessage: text });
}

/** Gives a waiting download this address if it fits. True when the app accepted it. */
async function tryRefresh(found, page) {
  const wanted = await app("/wanted");
  for (const job of wanted.filter((j) => matches(j, found))) {
    try {
      // Keep the recorded source page: the page that triggered this may be a redirect.
      await app(`/refresh/${job.id}`, await context(found.url, job.referer || page));
      await note(`New link found for ${job.filename}. Resuming.`);
      return job.id;
    } catch (e) {
      await note(e.message);
    }
  }
  return null;
}

async function send(url, page, extra) {
  await app("/add", await context(url, page, extra));
  await note("Sent to Tributary.");
}

// Stream and file responses, listed in the popup and checked against waiting downloads.
chrome.webRequest.onHeadersReceived.addListener((d) => {
  if (d.tabId < 0 || d.statusCode >= 300) return;
  const kind = classify(d.url, d.responseHeaders);
  if (!kind) return;
  const found = {
    url: d.url, kind, size: kind === "file" ? totalSize(d.responseHeaders) : 0,
    filename: nameFrom(header(d.responseHeaders, "content-disposition"), d.url),
  };
  if (isNoise(d.url, kind, found.size, d.type)) return;
  queue(async () => {
    const key = `tab${d.tabId}`;
    const list = (await chrome.storage.session.get(key))[key] ?? [];
    if (!list.some((f) => f.url === found.url)) {
      const next = [...list, found].slice(-30);
      await chrome.storage.session.set({ [key]: next });
      await chrome.action.setBadgeText({ tabId: d.tabId, text: String(next.length) }).catch(() => {});
    }
    const { refreshing = {} } = await chrome.storage.session.get("refreshing");
    const jobId = refreshing[d.tabId];
    if (jobId === undefined) return;
    if ((await tryRefresh(found, "").catch(() => null)) === jobId) await finishRefresh(d.tabId);
  });
}, { urls: ["<all_urls>"] }, ["responseHeaders"]);

// Storage updates run one at a time so none overwrites another.
let chain = Promise.resolve();
function queue(task) {
  chain = chain.then(task).catch(() => {});
}

chrome.tabs.onRemoved.addListener((id) => chrome.storage.session.remove(`tab${id}`));
chrome.tabs.onUpdated.addListener((id, change) => {
  if (change.status === "loading" && change.url) queue(() => chrome.storage.session.remove(`tab${id}`));
});

// Take over the browser's own downloads. The browser keeps them if the app cannot.
chrome.downloads.onCreated.addListener(async (item) => {
  // finalUrl, not url: after a page forwards to a file, url is still the page.
  const url = item.finalUrl || item.url;
  if (item.state !== "in_progress" || item.byExtensionId || !/^https?:/i.test(url)) return;
  const { capture, token } = await config();
  if (!capture || !token) return;
  await chrome.downloads.pause(item.id).catch(() => {});
  try {
    const found = {
      url, kind: "file", size: item.totalBytes > 0 ? item.totalBytes : 0,
      filename: item.filename.split(/[\\/]/).pop() || nameFrom("", url),
    };
    const renewed = await tryRefresh(found, item.referrer);
    if (renewed === null) await send(url, item.referrer);
    else await closeRefreshTabs(renewed);
    await chrome.downloads.cancel(item.id);
    await chrome.downloads.erase({ id: item.id });
  } catch (e) {
    await note(`${e.message} The browser is downloading this one.`);
    await chrome.downloads.resume(item.id).catch(() => {});
  }
});

// Expired links: reload the source page in a background tab and watch for the file.
async function finishRefresh(tabId) {
  const { refreshing = {} } = await chrome.storage.session.get("refreshing");
  if (!(tabId in refreshing)) return;
  delete refreshing[tabId];
  await chrome.storage.session.set({ refreshing });
  await chrome.tabs.remove(Number(tabId)).catch(() => {});
}

async function closeRefreshTabs(jobId) {
  const { refreshing = {} } = await chrome.storage.session.get("refreshing");
  for (const [tabId, id] of Object.entries(refreshing)) if (id === jobId) await finishRefresh(tabId);
}

async function checkWanted() {
  const { autoRefresh, token } = await config();
  if (!autoRefresh || !token) return;
  const { refreshing = {}, tried = {} } = await chrome.storage.session.get(["refreshing", "tried"]);
  // Tabs that found nothing are closed on the next check.
  for (const tabId of Object.keys(refreshing)) await finishRefresh(tabId);
  const wanted = await app("/wanted").catch(() => []);
  const job = wanted.find((j) => /^https?:/i.test(j.referer ?? "") && !(Date.now() - tried[j.id] < 3600_000));
  if (!job) return;
  const tab = await chrome.tabs.create({ url: "about:blank", active: false });
  await chrome.storage.session.set({ refreshing: { [tab.id]: job.id }, tried: { ...tried, [job.id]: Date.now() } });
  await chrome.tabs.update(tab.id, { url: job.referer });
}

chrome.alarms.onAlarm.addListener(() => checkWanted());
chrome.alarms.get("wanted").then((a) => a || chrome.alarms.create("wanted", { periodInMinutes: 1 }));

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.create({ id: "send", title: "Download with Tributary", contexts: ["link", "video", "audio", "image"] });
  chrome.contextMenus.create({ id: "page", title: "Download this page's video with Tributary", contexts: ["page"] });
});

chrome.contextMenus.onClicked.addListener((info, tab) => {
  const media = info.menuItemId === "page";
  const url = media ? info.pageUrl : info.linkUrl || info.srcUrl;
  send(url, info.pageUrl, media ? { media: true, filename: tab?.title } : {}).catch((e) => note(e.message));
});

// The button drawn on a video.
async function sendVideo(message, sender) {
  const page = sender.url || sender.tab.url;
  const key = `tab${sender.tab.id}`;
  const found = (await chrome.storage.session.get(key))[key] ?? [];
  const { url, media } = videoSource(message.src, page, found);
  const title = (sender.tab.title || "video").replace(/^\(\d+\)\s*/, "").replace(/\s+-\s+YouTube$/, "");
  await send(url, page, media ? { media, quality: message.quality, filename: title } : {});
}

const tasks = {
  ping: () => app("/ping"),
  send: (m) => send(m.url, m.page, m.extra),
  video: sendVideo,
};

chrome.runtime.onMessage.addListener((message, sender, reply) => {
  if (sender.id !== chrome.runtime.id || !tasks[message.type]) return;
  const task = tasks[message.type](message, sender);
  task.then(() => reply({ ok: true }), (e) => reply({ ok: false, error: e.message }));
  return true;
});
