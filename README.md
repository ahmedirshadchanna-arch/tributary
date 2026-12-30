# Tributary

A desktop download manager for Windows. It splits a file into pieces, fetches them over several
connections (optionally through your own proxies) and resumes where it stopped, even after the
link has expired.

## Run it

Install with `Tributary-Setup.exe` (per user, no admin rights), or run the built program directly:

    .\target\release\tributary.exe

Rebuild the program with `.\build.ps1`, or the installer with `.\build-installer.ps1`.
The installer includes ffmpeg, Node.js and yt-dlp; see `installer\THIRD-PARTY.txt` before sharing it.

## Connect the browser

When Tributary opens it lists the browsers it finds (Edge, Chrome, Brave, Vivaldi, Opera).

1. Click **Set up** next to your browser. Its extensions page and the `extension` folder open.
2. Turn on **Developer mode**, click **Load unpacked** and choose that folder.

Pairing is automatic. Browsers do not let a program add a local extension by itself; a one-click
install would need the extension published in the Chrome Web Store and Edge Add-ons.
Firefox is not supported.

## Windows

A download sent by the browser opens **Download file info** (name, folder, size), then a progress
window with each connection, then **Download complete**. Either prompt can be turned off in Options.

## What it does

| Need | How |
| --- | --- |
| Catch downloads | The extension takes over browser downloads and lists streams and files it sees on a page. |
| Speed | Up to 32 HTTP/1.1 connections per file. A finished connection splits the largest remaining piece. |
| Several routes | Direct plus any HTTP or SOCKS5 proxies you add. Failing or slow routes lose their pieces to better ones. |
| Resume | Progress is flushed to disk and then recorded in SQLite about once a second. |
| Expired links | On 401, 403 or 410 the extension reopens the source page and watches for a new link. |
| Streams | `.m3u8`, `.mpd` and video pages go to yt-dlp, and ffmpeg joins audio and video without re-encoding. |

## Limits

- Proxies only help when the server limits each address. They cannot exceed your line speed. None are bundled.
- Renewing a link works when the source page asks for the file again by itself (most players). If it
  needs a click, open the page from the app and click download; the waiting file takes the new link.
- A renewed link is accepted only if size (and either the server's tag or sampled bytes) match.
- Servers without range support get one connection and cannot resume.
- DRM-protected video is not supported.
- Streams use one route (direct, or the first proxy if direct is off).
- `yt-dlp.exe` sits next to the app. `ffmpeg` must be on PATH or next to the app.
- Cookies for unfinished downloads are stored unencrypted in `%APPDATA%\app.tributary.desktop\tributary.db`.
- The app must be running for the extension to hand it downloads. Closing the window keeps it in the
  system tray; right-click the tray icon to pause, resume or quit.
- After its first run it starts with Windows, hidden in the tray. Turn that off in Settings.

## Layout

    engine/     Rust engine, `trib` command line tool, end-to-end tests
    src-tauri/  desktop shell
    ui/         React interface (`npm --prefix ui run dev` shows it with sample data)
    extension/  Manifest V3 extension

## Test

    cargo test -p tributary-engine
    node --test (run inside extension/)

## Download

Get the Windows installer from [Releases](https://github.com/ahmedirshadchanna-arch/tributary/releases/latest). It is not code-signed, so Windows may warn you before it runs.

## Licence

MIT: see LICENSE. The installer also contains ffmpeg, yt-dlp and Node.js under their own licences: see installer/THIRD-PARTY.txt.
