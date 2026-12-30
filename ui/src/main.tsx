import "@fontsource/ibm-plex-sans/400.css";
import "@fontsource/ibm-plex-sans/500.css";
import "@fontsource/ibm-plex-sans/600.css";
import { createRoot } from "react-dom/client";
import App from "./App";
import { DownloadWindow } from "./DownloadWindow";
import "./styles.css";

// The desktop shell marks download windows; "?download=1&prompt=1" previews one in a browser.
declare global { interface Window { __download?: { id: number; prompt: boolean } } }
const query = new URLSearchParams(location.search);
const one = window.__download ?? (query.has("download") ? { id: Number(query.get("download")), prompt: query.has("prompt") } : null);

createRoot(document.getElementById("root")!).render(one ? <DownloadWindow {...one} /> : <App />);
