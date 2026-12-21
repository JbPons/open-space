# Rust migration audit

Date: 2026-12-21. Atrium 2.3.1 (arm64 Mac build), measured on an Apple M4 Pro, 24 GB, macOS 27.2.1.
Tools: Electron 44.5.1, Node 24.15.0, rustc 1.100.1, Tauri crate 2.13.1.
No application code was changed to write this report.

Units: file sizes from release assets and `stat` are decimal MB (10^6 bytes). `du` sizes are MiB (2^20 bytes) and are written MiB. Every figure has its command in the appendix.

## Verdict: partly worth it

Moving Atrium to Rust would shrink the download and the install a lot, and it would do almost nothing for speed or CPU.

- **Worth doing, cheaply, without Rust:** two small fixes cut about 49 MiB of the install and 60 to 90 MB of the server's idle memory (section 6).
- **Worth considering, if size matters:** replacing the Electron shell with a Tauri shell, keeping the Node server as a bundled sidecar. It cuts the install by about 57% and the download by about 65%, and the idle memory of Atrium's own processes by about 185 MB. It costs roughly 11 to 18 weeks and brings real risks (a different web engine, no `<webview>`, a new updater, the keys vault format).
- **Not worth it:** rewriting the Node server (28.8k lines, plus 21.5k lines of tests) in Rust. It would save about another 150 to 200 MB of memory, for 6 to 9 months of work on a code base that gets about 175 server commits a month. No CPU problem exists to fix: the server's median CPU is 2.7% of one core and the UI's is about 0%.

Why "partly": 95.6% of the installed app is the Electron runtime, so the size win lives in the shell, not in Atrium's own code. The performance win does not exist: a hello-world Tauri app starts in 0.23 s against 0.25 s for a hello-world Electron app, and a streaming session costs the UI 3.4% of one core. And Atrium's own processes are only 14% of the memory of the process tree it runs: whatever Rust does, the agents and their MCP servers keep about 5.9 GB.

## 1. What the app weighs

| Measure | Value | Source |
| --- | --- | --- |
| Download, macOS arm64 dmg | 131.6 MB | release assets (A1) |
| Download, macOS x64 dmg | 138.5 MB | A1 |
| Download, Windows x64 installer | 114.3 MB | A1 |
| Installed app (arm64) | 298 MiB | `du` (A2) |
| Electron Framework inside it | 285 MiB (95.6%) | A2 |
| `app.asar` + unpacked files (everything Atrium wrote) | 8.0 + 2.6 MiB | A2 |
| Hello-world Electron app, same Electron version | 288 MiB | A5 |
| Atrium minus the hello world | 10 MiB | computed |

Inside the Electron Framework (A2): the binary is 192 MiB, resources 74 MiB, libraries 18 MiB. The resources hold 110 translated `.lproj` folders of 48.8 MiB in total (Atrium ships two languages), `resources.pak` 12 MiB and `icudtl.dat` 10.4 MiB. The libraries hold a 15.8 MiB software GL renderer.

Atrium's own code (A3), after `npm run build` and `npm run app:build`:

| Part | Raw | Gzip |
| --- | --- | --- |
| UI, JS (128 files) | 3.94 MB | 1.30 MB |
| UI, CSS | 0.88 MB | 0.14 MB |
| UI total with fonts and images | 5.6 MB | 2.2 MB |
| Server bundle (`out/server/index.js`) | 1.97 MB | |
| Codex adapter (`out/codex-acp.mjs`) | 2.45 MB | |
| Electron main bundle (`out/desktop/main.js`) | 0.55 MB | |
| Whole `out/` folder | 11.7 MiB | 3.6 MB |

Reading: Atrium's own code is about 3.6 MB once compressed. Rust could shrink the server bundle from 2 MB to something similar, so the code is not where the size is.

Source size (A4): the UI has 37.5k lines of TS/TSX plus 8.8k lines of CSS, the server 28.8k lines, `shared/` 5.4k lines, the Electron main process 579 lines. Tests: 21.5k lines for the server, 4.2k for the UI, 1.5k shared.

## 2. Memory and CPU of the running app

Read only, on a daily-use instance (macOS Activity numbers, not a lab): 31 samples, one every 10 s over 5 minutes, only the process type is read, never its arguments (A6).

| Process | RSS median | RSS max | CPU median | CPU p90 | CPU max |
| --- | --- | --- | --- | --- | --- |
| Renderer (the UI) | 458 MB | 514 MB | 0.0% | 0.4% | 44.2% |
| Node server (Electron utility process) | 255 MB | 287 MB | 2.7% | 11.4% | 100% |
| Main process | 96 MB | 104 MB | 0.0% | 0.0% | 0.2% |
| GPU process | 59 MB | 62 MB | 0.0% | 0.0% | 0.0% |
| Network service | 38 MB | 38 MB | 0.0% | 0.1% | 0.1% |
| Audio service | 33 MB | 34 MB | 0.0% | 0.0% | 0.0% |
| Total | 952 MB (mean) | 1021 MB | 9.0% (mean) | | |

The CPU maxima are one sample each (the server hit 23% once and 100% once, the renderer 44% once, out of 31). Most of the time every process is idle. A 10 s `sample` of the renderer and of the server found every thread parked in the kernel wait calls, with no running stack, so there is no steady CPU hot spot to fix (A7). The earlier reading of a renderer at 34% was a burst, not a steady state.

RSS counts shared pages. The more honest figure is the footprint (memory the process owns, `footprint`, A8): renderer 427 MB, server 237 MB, GPU 219 MB, main 54 MB, network 9 MB, audio 8 MB, total 954 MB. The GPU process is large here because Chromium keeps the window's drawing surfaces there (the Tauri test in section 4 shows the same effect).

### What Atrium runs, next to what Atrium is

The Node server starts the agents. Under it, at the same moment (A9):

| Group | Processes | RSS |
| --- | --- | --- |
| Atrium's own six processes | 6 | 0.95 GB |
| `claude` | 8 | 1.44 GB |
| Node programs (mostly MCP servers) | 42 | 2.51 GB |
| Browser automation MCP servers | 14 | 0.96 GB |
| Other MCP servers and tools | about 32 | about 1.0 GB |
| Everything under the server | 96 | 5.9 GB |

Atrium's share of the whole tree is about 14%. Those MCP servers come from the user's own agent configuration, one copy per session, and no change in Atrium's language touches them.

## 3. Startup and UI cost on a throwaway instance

A clean instance (`PORT=4949`, empty data folder, bundled server, A10). The packaged app itself was not started a second time: it hosts the live sessions and shares its user data, and a second copy would quit on the single instance lock.

| Measure | Result |
| --- | --- |
| Server boot to first HTTP answer, bundled (`out/server/index.js`), 5 runs | median 0.321 s (0.303 to 0.326) |
| Same, running the TypeScript sources directly, 5 runs | median 0.466 s |
| Server memory 5 s after boot, bundled | RSS 262 MB, footprint 212 MB |
| Same server after one streamed session and 3 minutes | RSS 78 MB, footprint 61 MB |
| UI, first paint / first contentful paint | 28 ms / 128 ms |
| UI, load event | 17 ms |
| UI, JS heap | 11 to 16 MB |
| UI, empty app, 10 s | main thread 98% idle, 0 long tasks |
| UI, home screen with the animated strip, 15 s | main thread busy 3.2% (script 88 ms, style 136 ms) |
| UI, session streaming 300 lines from a fast model, 40 s | main thread busy 3.4% (script 288 ms, style 374 ms, layout 32 ms), 0 long tasks |

The animated strip at the bottom is one canvas redrawn from `requestAnimationFrame`: about 70 ms of script in 15 s, 0.5% of a core. It is not a performance problem any more.

Two things stand out. The V8 heap holds only 24 to 27 MB of live data while the server's footprint is 200 MB at boot (A11): most of the boot memory is young-generation slack and native code, not Atrium's data. And that memory falls by itself once the server has been idle (61 MB footprint). The live server's 237 to 255 MB is therefore the working set of a long-lived instance, which a Rust server would also have to carry in some form (state of the sessions, logs, caches), only in a more compact shape.

What was not measured: the cold start of the packaged app, a long session history in the live renderer (the throwaway had one short session), Windows.

## 4. Electron against Tauri, measured

Both are hello-world apps built on this Mac (A12). Tauri 2.13.1 release build with `opt-level = "s"`, LTO, stripped, no CLI, assembled into an `.app` by hand. Electron 44.5.1 is the unmodified `Electron.app` plus three files.

| Measure | Electron 44.5.1 | Tauri 2.13.1 | Difference |
| --- | --- | --- | --- |
| `.app` size | 288 MiB | 2.9 MiB | 99% smaller |
| Binary alone | 192 MiB (framework) | 3.0 MB (1.3 MB gzip) | |
| Cold start to the page's `load` event, median of 5 | 0.252 s (0.247 to 0.281) | 0.229 s (0.222 to 0.240) | 23 ms |
| First launch after build (unsigned, Gatekeeper) | 1.70 s | 0.75 s | both slower |
| Idle footprint, all processes, after 6 s | 83 MB | 68 MB | 15 MB |
| Idle RSS, all processes | 356 MB | 160 MB | |

Then the same two shells loading Atrium's real UI from the throwaway server, window 1280 by 800, after 20 s, one launch each:

| Process | Electron footprint | Tauri (WebKit) footprint |
| --- | --- | --- |
| Main | 39 MB | 27 MB |
| GPU | 212 MB | 17 MB |
| Renderer / web content | 67 MB | 91 MB |
| Utility / network | 9 MB | 7 MB |
| Total | 327 MB | 142 MB |

The UI connected to the server in both (checked with `lsof`). The saving of about 185 MB comes almost entirely from the GPU process. A single launch per shell is a thin sample, and the UI was nearly empty: treat it as an order of magnitude. The page itself costs more in WebKit (91 MB against 67 MB), so a UI with a long history would eat part of the gain.

What the Tauri side does not give: it needs the user's WebKit (macOS) or WebView2 (Windows, preinstalled on Windows 11, a bootstrap step on Windows 10), so the UI runs on a different engine than the one Atrium is developed and tested on. The architecture notes say the UI is used daily in a Chromium browser and "not tested" in Safari. WebKit rendering was not checked beyond "the page loads and connects".

## 5. The parts, and what each would become

Effort is one developer's weeks, a judgment from the line counts and the dependencies, not a measurement.

| Part | Today | In a Tauri shell | In a full Rust app | Effort |
| --- | --- | --- | --- | --- |
| Electron main process (`desktop/`, 579 lines + preload) | windows, menus, tray (Windows), notifications, dock badge, single instance, "taken out" windows with saved bounds | Rust shell code and plugins | same | 3 to 4 weeks |
| Updater (`electron-updater`, GitHub release feed, blockmaps) | auto update on Mac and Windows | `tauri-plugin-updater`, own signing key, new feed format. Installed copies cannot jump to it by themselves: a last Electron release would have to carry them over, or people reinstall | same | 1 to 2 weeks, plus a transition release |
| Keys vault (`safeStorage` in the main process, `server/vault.ts`) | values sealed in Electron's format, key in the Keychain / DPAPI | `keyring` crate, but existing values are in Electron's `safeStorage` format and must be read by the new code, or the user enters the keys again | same | 1 to 2 weeks |
| Embedded claude.ai view (`<webview>`, one partition per account, custom user agent) | Electron `webview` tag | No equivalent. Tauri's multiple webviews are unstable and per-account storage needs a recent macOS | same | 2 to 4 weeks, or the feature is cut down |
| Node server (`server/`, 28.8k lines) | runs inside Electron's Node | kept as a sidecar, which means shipping Node (120 MB binary, 39 MB gzip) | rewrite in Rust with `axum` or similar | sidecar 1 week, rewrite 6 to 9 months |
| `node-pty` terminal (`server/terminal.ts`) | native module, unpacked from the asar | stays Node | `portable-pty` crate, Windows ConPTY included | 1 to 2 weeks |
| Agent Client Protocol client (`@agentclientprotocol/sdk` 2.15) | JS SDK | stays Node | Rust crate `agent-client-protocol` exists (5.9.0), parity not checked | 2 to 3 weeks |
| Codex adapter (`out/codex-acp.mjs`, 2.45 MB) | JavaScript, started with the user's own Node (Atrium does not ship Node) | unchanged | unchanged: still needs a JS runtime on the machine | 0 |
| Browser panel (`server/browser.ts`, 1.1k lines) | starts a separate Chrome and drives it over CDP | unchanged | WebSocket CDP client to port | 1 to 2 weeks |
| React UI (`src/`, 37.5k lines + 8.8k CSS) | Chromium | WebKit: xterm, CodeMirror, xyflow, dictation (microphone permission), drag and drop to retest | same | 3 to 5 weeks of WebKit testing and fixes |
| Security model (fuses: no `runAsNode`, signed asar only) | Electron fuses | Tauri capabilities and CSP, to review again | same | about 1 week |
| Background helper (`server/media-worker.ts`) | child process speaking JSON lines | unchanged | first and easiest module to port | 1 to 2 weeks |

Totals: Tauri shell with the Node sidecar, 11 to 18 weeks. Adding a full Rust server on top, another 6 to 9 months, with the Electron-only features and a 586-commit history (306 commits in the last 30 days, 176 of them touching `server/`) moving under the rewrite.

## 6. Gains for each option

| Option | Install | Download (macOS arm64) | Memory, Atrium's own processes | Speed and CPU | Cost |
| --- | --- | --- | --- | --- | --- |
| 0. Status quo | 298 MiB | 131.6 MB | 954 MB footprint | no problem seen | 0 |
| 1. Status quo plus the two fixes below | about 249 MiB (-16%) | not measured, locales compress well so less than -16% | server idle -60 to -90 MB | none | 1 to 3 days |
| 2. Tauri shell, Node sidecar | about 130 MiB (-57%) | about 45 MB (-65%, estimate: Node 38.6 MB gzip + `out/` 3.6 MB + shell 1.3 MB) | about -185 MB (-19%) | none measurable (hello world 23 ms faster) | 11 to 18 weeks |
| 3. Tauri shell, Rust server | 20 to 30 MiB (estimate, not measured) | 10 to 15 MB (estimate) | about -185 MB shell, -150 to -200 MB server (estimate: a bare Node process idles at 11 MB footprint, this server at 61 to 237 MB) | none measurable | 8 to 12 months |

In terms of the whole process tree (6.9 GB with the agents), option 2 is 2.7% and option 3 is about 5%.

The two fixes of option 1, both measured here but not applied:

- **Keep only the languages Atrium ships.** electron-builder's `electronLanguages` setting drops the other locale folders: 48.8 MiB of the 298 MiB are 110 translations of which the app uses two. `en.lproj` + `fr.lproj` weigh 1.3 MiB.
- **Smaller young generation for the server.** Starting the bundled server with `--max-semi-space-size=2` lowered its footprint 5 s after boot from 186 to 214 MB to 122 to 128 MB (4 runs each, A11). This was measured with the system Node 24. It must be re-checked inside Electron's utility process (`execArgv`) before relying on it.

### What would help more than Rust (not done, one line each)

- **Share or start on demand the MCP servers per session.** They hold 5 GB out of 6.9 GB, against Atrium's 0.95 GB.
- **Find what the 212 to 219 MB GPU process holds.** It is 22% of Atrium's footprint, and the Tauri test shows it is not inherent to rendering this UI.
- **Profile a long-lived renderer.** 458 MB median in the live app against 11 to 16 MB of JS heap on a fresh page: the cost scales with loaded conversations, and that is a UI question (virtualised lists, unloading old sessions) that every shell option keeps.

## 7. Risks

- **A different web engine.** The UI is developed and tested on Chromium. WebKit has other rules for rendering, input and dictation. The fix list is unknown until a pass is made, and every UI change after that has to stay compatible.
- **Features Tauri does not match.** The `<webview>` for claude.ai with one partition per account has no drop-in equivalent.
- **Updates.** Two feeds, two signing schemes, and a hand-over release. Anyone who skips it has to reinstall.
- **Stored keys.** Sealed values are in Electron's format. Reading them from Rust, or asking users to enter keys again, is a one-way step.
- **Node still needed.** The Codex adapter needs a JavaScript runtime however the rest is built, and the sidecar option ships 120 MB of Node to keep the server.
- **A moving target for a rewrite.** About 175 server commits a month, so a port would chase the original for its whole length.
- **Two UIs to support during the transition.** Electron and Tauri builds side by side, on two web engines.
- **Windows is untested here.** WebView2 and the Windows installer were not measured. The size win is likely similar (the installer is 114 MB), the risk list is not shorter.

## 8. A staged path, if the answer to "does the download size matter" is yes

Each stage ships on its own and has a stopping point.

1. **Cheap fixes (days).** The two items of option 1, then measure again on the packaged app. Stop here if size and memory are acceptable.
2. **UI on WebKit (2 to 4 weeks).** Add a WebKit run to the browser tests and fix what breaks. This helps Safari and phone users today and is the biggest unknown of the migration, so it comes first.
3. **Separate the shell (1 to 2 weeks).** Put the desktop features behind one small interface. The seam exists already: `openSpaceDesktop` in the preload exposes five entries, and the main process talks to the server through a few typed messages.
4. **Tauri shell with the Node sidecar, macOS only, beta channel (6 to 10 weeks).** Updater, vault reader, notifications, windows, tray. Run next to the Electron build.
5. **Transition release and removal of Electron (2 to 3 weeks).** One last Electron release carries users to Tauri, then Windows follows.
6. **Only if new evidence appears, move leaf modules of the server to Rust helpers,** starting with the media worker and the terminal, never the whole server.

What would change the verdict: a measured CPU problem in the server (today median 2.7%), a Windows download size that hurts adoption, Tauri's multiple webviews leaving the unstable state, or the server doing heavy local work (indexing, large diffs) that it does not do now.

## Appendix: commands

Replace `$S` by any scratch folder. The code figures were taken on `main` just after the 2.3.1 release.

**A1. Release assets**

```
gh release view v2.3.1 --repo Fantomiald/open-space --json assets --jq '.assets[] | [.name, .size] | @tsv'
```

**A2. Installed size**

```
du -sh /Applications/Atrium.app
du -sh /Applications/Atrium.app/Contents/Frameworks/* | sort -h | tail -3
du -sh /Applications/Atrium.app/Contents/Resources/app.asar /Applications/Atrium.app/Contents/Resources/app.asar.unpacked
cd "/Applications/Atrium.app/Contents/Frameworks/Electron Framework.framework/Versions/A"
du -sh * Resources/* | sort -h | tail -6 ; du -ck Resources/*.lproj | tail -1
```

**A3. Own code**

```
npm ci && npm run build && npm run app:build
du -sk dist out
find dist -type f | xargs ls -l | awk '{s+=$5} END {print s}'
tar cf - out | gzip -6 | wc -c
```

**A4. Lines of code**

```
find server -name '*.ts' ! -name '*.test.*' | xargs cat | wc -l      # likewise for src, shared, desktop
git log --since=2026-11-21 --oneline -- server | wc -l
```

**A5. Hello-world Electron**

```
cp -R node_modules/electron/dist/Electron.app $S/Hello.app      # after: node node_modules/electron/install.js
# add Contents/Resources/app/{package.json,main.js,index.html}: a window that loads index.html
du -sk $S/Hello.app
```

**A6. Live sampling (one sample, loop it every 10 s)**

```
ps -axo rss=,%cpu=,command= | awk '
  $3 ~ /^\/Applications\/Atrium.app\// {
    t = "main"
    if (match($0, /--type=[a-z-]+/)) t = substr($0, RSTART + 7, RLENGTH - 7)
    if (match($0, /--utility-sub-type=[A-Za-z.]+/)) t = t ":" substr($0, RSTART + 19, RLENGTH - 19)
    rss[t] += $1 / 1024; cpu[t] += $2 }
  END { for (t in rss) printf "%-40s %6.0f MB  %5.1f %%cpu\n", t, rss[t], cpu[t] }'
```

**A7. Hot stacks of the running app**

```
sample <renderer pid> 10 -file $S/renderer.txt     # then read "Sort by top of stack" at the end
sample <node service pid> 10 -file $S/server.txt
```

**A8. Footprint per process**

```
footprint -p <pid> | grep -m1 Footprint
```

**A9. Processes under the server**

Walk `ps -axo pid=,ppid=,rss=,comm=` down from the pid of the Node service and sum RSS by executable name (never print the arguments).

**A10. Throwaway instance and UI profile**

```
PORT=4949 OFFICE_DIR=$S/office OFFICE_ROOTS=$S/work node out/server/index.js &      # stop it with kill <its pid>
# open the /pair?secret=... address it prints, then in a browser driven by Playwright:
#   cdp = await page.context().newCDPSession(page)
#   Performance.enable / Profiler.start ... Profiler.stop / Performance.getMetrics
#   PerformanceObserver({ entryTypes: ['longtask'] })
```

Boot time: spawn the server and poll `http://127.0.0.1:4949/` every 10 ms until it answers, 5 runs.

**A11. Server memory and the young-generation flag**

```
node [--max-semi-space-size=2] --import ./probe.mjs out/server/index.js
# probe.mjs: after 5 s write process.memoryUsage() to a file; then: footprint -p <pid>
```

**A12. Tauri hello world and the two cold-start benchmarks**

`Cargo.toml`: `tauri = "2"`, `tauri-build = "2"`, `[profile.release] opt-level = "s"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`. `main.rs`: `tauri::Builder::default().run(tauri::generate_context!())`. `tauri.conf.json`: one 900 by 600 window, `frontendDist` pointing at a folder with one page, bundle inactive.

```
cargo build --release           # then copy the binary into HelloTauri.app/Contents/MacOS with a minimal Info.plist
```

The page requests `http://127.0.0.1:18765/ready` from its `load` event. A small script listens on that port, starts the app, and records the time until the request arrives (5 runs, median). After 6 s it sums `footprint` over the app's process tree and over the new `com.apple.WebKit.*` processes (they are not children of the app). For the real-UI comparison the window opens the throwaway instance's `/pair?secret=...` address and the same sum is taken after 20 s.
