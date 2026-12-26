# iDrive Installer — Full Optimization Audit

**Scope:** Full-stack audit of `/Users/koray/Documents/BMWCarPlayApp` (Rust/Tauri 2 backend under `src-tauri/` and TypeScript/Vite frontend under `src/`).  
**Mode:** Read-only analysis. No source files were modified.

---

### 1) Optimization Summary

* **Current optimization health:** **Moderate.** Core correctness, security boundaries, and frontend bundle size (76 KB JS / 11 KB CSS) are in good shape, and tests pass cleanly. However, there are clear runtime bottlenecks under real-world usage: O(N²) DOM teardown during install log bursts, unpooled HTTP clients + uncached GitHub Releases API calls (risking instant 60 req/hr unauthenticated rate-limiting), 2×–3× full-archive RAM duplication, blocking synchronous I/O inside Tokio async tasks, and ~500+ LOC of duplicated UI/backend utility code.
* **Top 3 highest-impact improvements:**
  1. **Eliminate per-log-entry full DOM teardown + virtualize/window LogsView** (`src/main.ts`, `src/views/sidebar.ts`, `src/views/logsView.ts`) — prevents UI freeze during active SSH/USB installs.
  2. **Share a single pooled `reqwest::Client`, add GitHub ETag (`If-None-Match`) + client-side channel filtering** (`src-tauri/src/core/http.rs`, `src-tauri/src/releases/mod.rs`, `src/views/unitView.ts`, `src/views/cicView.ts`) — eliminates redundant TLS handshakes and protects against GitHub's 60 req/hr unauthenticated rate limit.
  3. **Stream downloads & archives to disk without 2×–3× RAM buffering, and keep a persistent `File` handle in `Logger`** (`src-tauri/src/core/http.rs`, `src-tauri/src/core/archive.rs`, `src-tauri/src/core/logger.rs`, `src-tauri/src/units/*.rs`) — cuts peak RAM by 60–75% and removes per-log-line open/close syscalls on Tokio workers.
* **Biggest risk if no changes are made:** During a real car installation emitting hundreds of log lines, the WebView can freeze/drop input focus due to O(N²) DOM rebuilds inside an `aria-live="polite"` container, while rapid tab/channel toggling can exhaust GitHub's 60 req/hr unauthenticated IP quota and silently force the app into offline mode.

---

### 2) Findings (Prioritized)

#### F-01: Per-Log-Entry Full DOM Teardown of Sidebar and LogsView (O(N²) UI Freeze)
* **Title:** Per-Log-Entry Full DOM Teardown of Sidebar and LogsView
* **Category:** Frontend / CPU / Memory
* **Severity:** Critical
* **Impact:** UI responsiveness, main-thread CPU time, input focus retention during installs
* **Evidence:**
  * `src/main.ts:199-210` (`subscribeLogEntries` calls `renderSidebarOnly()` on every event, and `renderMainOnly()` whenever `activeTab === "logs"`).
  * `src/views/sidebar.ts:36-37` (`clearEl(container)` tears down the entire sidebar and all 10 button listeners just to increment the log counter).
  * `src/views/logsView.ts:46-53, 157-160, 192-206` (`clearEl(container)` destroys `<select>` and `<input type="search">` and rebuilds up to 5,000 `.log-line` rows = 25,000 DOM nodes inside `aria-live="polite"`).
* **Why it’s inefficient:** Receiving 500 log lines while on the Logs tab triggers 500 full sidebar rebuilds plus ~125,000 row creations (~625,000 DOM elements), drops search input focus on every log event, and forces expensive accessibility-tree recalculations on `aria-live="polite"`.
* **Recommended fix:** Cache a direct reference to the sidebar log-count `<span>` and mutate `textContent` in place. On `logsView`, batch incoming entries via `requestAnimationFrame` (or 100 ms throttle), prepend only matching new rows using a `DocumentFragment` without destroying the filter bar, cap rendered DOM rows (e.g., latest 250 with "Show more" or virtualization), and remove `aria-live="polite"` from the bulk log list.
* **Tradeoffs / Risks:** Minor state-sync complexity if `clear_logs` is clicked while a batch is queued (flush/reset queue on clear).
* **Expected impact estimate:** **>95% reduction** in DOM mutations and main-thread CPU time during installs.
* **Removal Safety:** Safe
* **Reuse Scope:** module (`src/main.ts`, `src/views/sidebar.ts`, `src/views/logsView.ts`)

---

#### F-02: Uncached GitHub Releases API + Re-Fetching on Every Channel Toggle (60 req/hr Rate-Limit Exhaustion)
* **Title:** Uncached GitHub Releases API and Redundant IPC Refetches on Channel Toggle
* **Category:** Network / Caching / Reliability
* **Severity:** High
* **Impact:** Latency, GitHub API rate-limit budget (60 req/hr unauthenticated), UI flicker
* **Evidence:**
  * `src-tauri/src/releases/mod.rs:143-211`: Every `fetch_releases_cmd` calls `GET https://api.github.com/repos/{repo}/releases?per_page=40` with no `If-None-Match` / ETag or TTL cache. On HTTP 403 rate limit, lines `206-209` silently fall back to `offline_mode = true` without logging the rate-limit error.
  * `src/views/unitView.ts:793-818` and `src/views/cicView.ts:346-374`: Toggling Stable / Beta / Pre-release checkboxes calls `loadReleasesForCurrent()` over IPC/network even though `ReleaseInfo.channel` is already present.
  * `src/views/unitView.ts:740-742` and `src/views/cicView.ts:333-335`: Switching packages wipes `state.releases` and re-fetches on every switch, with an async race condition if responses arrive out of order (`unitView.ts:212-238`).
* **Why it’s inefficient:** Unauthenticated GitHub API requests are capped at 60/hour per IP. A user clicking across 4 units and toggling Stable/Beta/Pre-release can exhaust the quota in minutes and get falsely stuck in offline mode.
* **Recommended fix:**
  1. Cache `(etag: Option<String>, fetched_at: Instant, releases: Vec<GhRelease>)` per `repo` in `AppState` (`tokio::sync::RwLock`). Send `If-None-Match` on stale refreshes (HTTP 304 does not consume GitHub quota). Distinguish HTTP 403 rate-limit from network offline.
  2. Fetch all channels once per package in the frontend and filter `state.releases` client-side by checkbox state; deduplicate in-flight requests and guard against stale async responses by checking `reqPkgId === state.selectedPackageId`.
* **Tradeoffs / Risks:** Slightly stale release lists until TTL expires (e.g., 5 minutes); mitigated by a `force_refresh` flag on the manual **Refresh** button.
* **Expected impact estimate:** **80–95% fewer** GitHub API calls; instant (<1 ms) channel filtering and tab switching.
* **Removal Safety:** Safe
* **Reuse Scope:** service-wide (`src-tauri/src/releases/mod.rs`, `src/api.ts`, `src/views/{unitView,cicView}.ts`)

---

#### F-03: New `reqwest::Client` Created Per HTTP Request (Zero TLS/TCP Pooling)
* **Title:** Per-Request `reqwest::Client` Instantiation
* **Category:** Network / CPU / Memory
* **Severity:** High
* **Impact:** Connection latency, CPU (TLS root store & handshake), memory churn
* **Evidence:**
  * `src-tauri/src/core/http.rs:6-13` (`build_http_client()`) is called fresh on every request in `http.rs:63`, `releases/mod.rs:144`, and `units/ssh_unlock.rs:249`.
  * `http.rs:8` also hardcodes `"idrive-installer/0.1.0"` instead of `env!("CARGO_PKG_VERSION")`.
* **Why it’s inefficient:** Each `reqwest::Client::builder().build()` reloads rustls root certificates, creates a new connection pool, and discards TCP/TLS keep-alive sessions (e.g., `launch_xayanix_evo_ssh_unlocker` at `ssh_unlock.rs:530-545` opens 3 separate TLS handshakes to `raw.githubusercontent.com`).
* **Recommended fix:** Create one shared `reqwest::Client` in `AppState` (`src-tauri/src/commands.rs:21-25`) with `concat!("idrive-installer/", env!("CARGO_PKG_VERSION"), " ...")` and pass `&reqwest::Client` down.
* **Tradeoffs / Risks:** None; `reqwest::Client` is internally `Arc`-backed and designed for reuse.
* **Expected impact estimate:** **100–300 ms saved per sequential HTTPS request** and reduced memory allocations.
* **Removal Safety:** Safe
* **Reuse Scope:** service-wide (`src-tauri/src/commands.rs`, `http.rs`, `releases/mod.rs`, `ssh_unlock.rs`)

---

#### F-04: Full-Archive RAM Buffering & 2×–3× Memory Duplication During Download and Extraction
* **Title:** Full-Archive RAM Buffering and Multi-Copy Extraction
* **Category:** Memory / I/O
* **Severity:** High
* **Impact:** Peak RAM usage (up to 1.5 GB worst-case against 512 MB cap), GC/allocator pressure
* **Evidence:**
  * `src-tauri/src/core/http.rs:71-88`: `resp.bytes().await` buffers the entire download in RAM before hashing and writing; `sha256_file` (`http.rs:21-24`) reads the entire file into RAM via `fs::read`. (Note: `Cargo.toml:26` already enables `reqwest`'s `"stream"` feature!)
  * `src-tauri/src/core/archive.rs:44-126`: Callers `fs::read` the whole compressed archive, then `extract_archive_by_name` decompresses all entries into `Vec<ArchiveEntry>`.
  * `src-tauri/src/units/entrynav2.rs:902-923` clones every `ArchiveEntry` (2× RAM); `entrynav2.rs:966-995` clones `entry.data` into `HashMap` and clones again into `files` (3× RAM); `nbt.rs:195-217, 256, 263` and `nbtevo.rs:1012-1017` similarly clone payload buffers.
* **Why it’s inefficient:** Large release archives (e.g., 50–150 MB) are held in memory simultaneously in compressed + extracted + validated copies.
* **Recommended fix:**
  1. Stream `resp.chunk().await` in `download_verified` into a buffered `.part` file while feeding `Sha256::new()`; rewrite `sha256_file` to hash in 64 KB chunks.
  2. Add `extract_archive_from_path(path: &Path)` streaming from `BufReader<File>`.
  3. Pass `Vec<ArchiveEntry>` by value (`into_iter()`) into validators so `entry.data` is moved instead of cloned.
* **Tradeoffs / Risks:** Slightly more code in `download_verified` to ensure `.part` cleanup on stream error.
* **Expected impact estimate:** **60–75% lower peak RAM** during downloads and package validation.
* **Removal Safety:** Safe
* **Reuse Scope:** service-wide (`core/http.rs`, `core/archive.rs`, `units/{entrynav2,nbt,nbtevo,cic}.rs`)

---

#### F-05: Blocking Synchronous I/O, DNS, TCP, and Compression Executed Directly on Tokio Worker Threads
* **Title:** Blocking Sync I/O & CPU Work on Tokio Async Worker Threads
* **Category:** Concurrency / Reliability / I/O
* **Severity:** High
* **Impact:** IPC responsiveness, event loop latency, concurrency under load
* **Evidence:**
  * `src-tauri/src/core/http.rs:21-24, 44-59, 85-88` (`std::fs::read`/`write`/`rename` in `async fn download_verified`).
  * `src-tauri/src/releases/mod.rs:180, 208, 276-277` (`scan_offline_cache` hashes every cached file synchronously inside `async fn list_releases`).
  * `src-tauri/src/core/ssh.rs:133, 144` (blocking `to_socket_addrs` + blocking `tcp_connect_car` up to 15 s × 3 profiles = 45 s inside `async fn SshSession::connect`).
  * `src-tauri/src/units/{entrynav2.rs:107,333, nbt.rs:407, nbtevo.rs:514-565,1174, ssh_unlock.rs:299-304,549}` (archive decompression, MD5/SHA-256 hashing, zip backup creation, and `find_python3()` subprocess spawn directly in `async fn`).
* **Why it’s inefficient:** Blocking Tokio's worker pool starves other async tasks (Tauri IPC commands, keepalives, UI log streaming).
* **Recommended fix:** Wrap archive extraction/validation, `scan_offline_cache`, `backup_cpa_files_locally`, `find_python3`, and `tcp_connect_car` in `tokio::task::spawn_blocking`, or use `tokio::fs` / `tokio::net::TcpSocket` (`Cargo.toml:25` already enables `tokio` `"fs"` and `"io-util"`).
* **Tradeoffs / Risks:** Owned values (`PathBuf`, `String`) must be moved into `spawn_blocking` closures.
* **Expected impact estimate:** Eliminates async runtime stalls (up to 15–45 s worst-case on dead IPs).
* **Removal Safety:** Safe
* **Reuse Scope:** service-wide

---

#### F-06: `Logger::log()` Opens and Closes the Log File on Every Single Log Line
* **Title:** Per-Line File Open/Close in `Logger::log()`
* **Category:** I/O / Concurrency
* **Severity:** High
* **Impact:** Syscall overhead, disk latency, interleaved writes
* **Evidence:** `src-tauri/src/core/logger.rs:61-68` runs `OpenOptions::new().create(true).append(true).open(&*self.file_path)` + `writeln!` on every `log()` call, without a mutex serializing file writes.
* **Why it’s inefficient:** Every log event performs an `open` + `write` + `close` syscall pair on the caller's thread (often a Tokio worker), and concurrent tasks can interleave partial lines.
* **Recommended fix:** Open the log `File` once in `Logger::new()`, store it inside `Arc<Mutex<Option<File>>>` (or under the existing `entries` lock), and write to the persistent handle.
* **Tradeoffs / Risks:** If the user deletes the log file while the app is running, writes go to the unlinked inode until restart (standard Unix behavior; acceptable for session logs).
* **Expected impact estimate:** **~10× faster** per-line logging with zero concurrent line interleaving.
* **Removal Safety:** Safe
* **Reuse Scope:** local file (`src-tauri/src/core/logger.rs`)

---

#### F-07: Missing Upload Stream Timeout & Rigid Total HTTP Timeout / No Transient Retries
* **Title:** Missing SSH Upload Timeout + Total HTTP Timeout Breaking Slow Downloads
* **Category:** Reliability / Network
* **Severity:** High
* **Impact:** Hang prevention over ENET, reliability on slow/flaky links
* **Evidence:**
  * `src-tauri/src/core/ssh.rs:297-312`: `upload_verified()` has **no** `tokio::time::timeout` around `ch.data(chunk)` or `ch.wait()`, unlike `exec()` (`ssh.rs:252`) and `download_bytes()` (`ssh.rs:366`). A half-open ENET drop hangs up to 150 s.
  * `src-tauri/src/core/http.rs:10`: `.timeout(Duration::from_secs(180))` caps *total* transfer time rather than idle read time, aborting slow active downloads; zero retry/backoff on transient `429`/`502`/`503`/`504` errors (`http.rs:63-70`, `releases/mod.rs:145-150`, `ssh_unlock.rs:250-260`).
  * `src-tauri/src/core/http.rs:85-88`: `dest_path.with_extension("part")` strips only the last extension (`foo.tar.gz` → `foo.tar.part`), risking collisions with `.tar.xz`, and leaks `.part` on error.
* **Why it’s inefficient:** Unbounded upload waits freeze the install UI on cable disconnect; total HTTP timeout fails valid slow downloads; single-shot API calls fail on transient GitHub 502/503s.
* **Recommended fix:** Wrap `upload_verified` stream + close wait in `tokio::time::timeout`; switch download client to `.read_timeout(Duration::from_secs(30))` (idle chunk timeout) with 2–3 jittered exponential-backoff retries on transient 5xx/connection errors; append `.part` to the full filename and delete on failure.
* **Tradeoffs / Risks:** Slightly longer failure time on persistent 5xx (capped at ~6 s total backoff).
* **Expected impact estimate:** Significantly higher install/download reliability on real-world car/mobile-hotspot connections.
* **Removal Safety:** Safe
* **Reuse Scope:** module (`src-tauri/src/core/ssh.rs`, `src-tauri/src/core/http.rs`)

---

#### F-08: 4–5 Sequential SSH Channel Round-Trips Per Uploaded File
* **Title:** Excessive Per-File SSH Channel Round-Trips in `upload_verified()`
* **Category:** Network / I/O
* **Severity:** High
* **Impact:** Total install duration over embedded QNX/Linux SSH daemons
* **Evidence:**
  * `src-tauri/src/core/ssh.rs:277-350`: Per file, opens 4 sequential channels: (1) `mkdir -p`, (2) `cat > tmp` (in 16 KB chunks), (3) `cksum tmp`, (4) `chmod && mv`.
  * `src-tauri/src/units/nbt.rs:490-496, 536-542`: Adds a 5th channel round-trip (`chmod {mode}`) after every `upload_verified`.
* **Why it’s inefficient:** Opening/closing 60–150 SSH channels for a 15–30 file package adds substantial latency on low-power automotive CPUs (QNX 6.5/6.6 / ARMv7).
* **Recommended fix:** Combine `mkdir -p '{parent}' && cat > '{tmp_path}'` into channel 1 (or batch `mkdir -p` once before the upload loop), accept an optional octal mode in `upload_verified` to eliminate `nbt.rs`'s 5th round-trip, and increase chunk size from 16 KB to 32 KB.
* **Tradeoffs / Risks:** Preserves identical `.tmp` + `cksum` + atomic `mv` safety guarantees.
* **Expected impact estimate:** **35–50% faster** multi-file SSH uploads.
* **Removal Safety:** Safe
* **Reuse Scope:** module (`src-tauri/src/core/ssh.rs`, `src-tauri/src/units/nbt.rs`)

---

#### F-09: Sequential Network Discovery Probes & Duplicate HSFZ/SSH Preflight Round-Trips
* **Title:** Sequential Port/Interface Discovery and Redundant Preflight Commands
* **Category:** Network / Concurrency
* **Severity:** High
* **Impact:** Discovery latency (2.8 s+ → ~400 ms), connect-to-install latency
* **Evidence:**
  * `src-tauri/src/core/net.rs:271-277`: Probes `candidates × [22, 31]` sequentially (350 ms each = up to ~2.8 s); `tcp_connect_car` (`net.rs:39`) calls `if_addrs::get_if_addrs()` on every connect; `net.rs:251, 255` open two separate TCP connections to `gw:6801` for VIN and SVK; `discover_gateway_udp` (`net.rs:69-80`) waits 800 ms per interface sequentially.
  * `src-tauri/src/units/entrynav2.rs:768-789`: Runs `probe_ssh_unit()` and then immediately runs a 2nd `exec` re-checking the exact same Linux/ARMhf/HMI markers.
  * `src-tauri/src/core/usb.rs:108-167`: macOS `list_macos_drives()` runs `1 + N` sequential `diskutil info` subprocesses; `validate_removable_mount()` and `eject_drive()` re-run the full scan.
* **Why it’s inefficient:** Independent network probes and read-only subprocesses wait on each other serially.
* **Recommended fix:** Resolve `local_link_local_addrs()` once per scan; run `(ip, port)` probes concurrently via `std::thread::scope`; reuse a single HSFZ TCP socket for VIN + SVK; remove the duplicate check in `entrynav2.rs:777-789`; parallelize `diskutil info` calls on macOS.
* **Tradeoffs / Risks:** None; all probes are read-only.
* **Expected impact estimate:** **60–80% faster** head-unit discovery and **~50% faster** macOS USB listing.
* **Removal Safety:** Safe
* **Reuse Scope:** module (`core/net.rs`, `core/usb.rs`, `units/entrynav2.rs`)

---

#### F-10: ~450–500 LOC of Duplicated Frontend UI & State Logic Across Views (**Reuse Opportunity**)
* **Title:** Copy-Pasted USB Picker, Release Picker, and Banner Components Across Views
* **Category:** Frontend / Maintainability / Build
* **Severity:** High
* **Impact:** Maintainability, bug drift surface, ~15–20% smaller JS bundle
* **Evidence:**
  * **USB drive loader + picker + FAT32 badge + eject UI (3×):** `src/views/unitView.ts:240-265, 1004-1119` (~140 LOC), `src/views/cicView.ts:192-216, 613-715` (~125 LOC), `src/views/sshOpenView.ts:88-115, 182-279` (~125 LOC).
  * **Release picker + channel helpers + package tabs + pre-download + notes (2×):** `src/views/unitView.ts:130-150, 212-238, 702-969` (~295 LOC), `src/views/cicView.ts:95-115, 163-190, 299-534` (~285 LOC).
  * **Safety banner (3×) & Result/Error banner (3×):** `unitView.ts:292-298, 1279-1301`, `cicView.ts:241-246, 785-805`, `sshOpenView.ts:60-78, 127-132`.
  * **File picker row (2×):** `cicView.ts:555-606`, `sshOpenView.ts:151-180`.
* **Why it’s inefficient:** Any optimization (e.g., client-side channel filtering, USB caching, targeted DOM updates) must be implemented and maintained in 2–3 separate places, increasing bundle size and regression risk.
* **Recommended fix:** Extract shared components under `src/components/{usbPicker.ts, releasePicker.ts, banners.ts, filePicker.ts}`.
* **Tradeoffs / Risks:** Moderate refactor effort; requires preserving view-specific callbacks.
* **Expected impact estimate:** **~450–500 LOC removed**, **~15–20% smaller** JS bundle, single point of maintenance.
* **Removal Safety:** Safe
* **Reuse Scope:** service-wide (`src/views/*`)

---

#### F-11: Duplicated Rust Backend Helpers & Missing Symlink Guard in `nbt.rs` (**Reuse Opportunity**)
* **Title:** Duplicated Backend Utilities Across Unit Modules
* **Category:** Maintainability / Reliability / CPU
* **Severity:** Medium
* **Impact:** Maintainability, consistency of security/safety guards, compile time
* **Evidence:**
  * `SshConnectionParams` → `SshAuth` manual mapping repeated **6×** (`commands.rs:170,254`, `entrynav2.rs:752`, `nbt.rs:414,767`, `nbtevo.rs:394`).
  * `sha256_hex` duplicated in `units/nbtevo.rs:126-130` (already in `core/http.rs:15-19`).
  * `safe_segment` / `safe_name` duplicated **3×** (`entrynav2.rs:869`, `nbt.rs:42`, `nbtevo.rs:132`).
  * `df -k` parser duplicated **3×** (`units/mod.rs:132`, `entrynav2.rs:1100`, `nbt.rs:89` — `units/mod.rs` breaks on wrapped lines).
  * Python 3 detector duplicated **2×** (`nbt.rs:850-868` vs `ssh_unlock.rs:444-462`).
  * Atomic USB `.part` write + sync + rename + verify duplicated **3×** (`nbt.rs:930-976`, `ssh_unlock.rs:137-166`, `cic.rs:277-318`), and `nbt.rs:936` lacks the `symlink_metadata` check present in `cic.rs` and `ssh_unlock.rs`.
  * `count_matching_md5s` (`entrynav2.rs:845-850`) is O(N×M) instead of O(N+M) via `HashMap`.
* **Why it’s inefficient:** Copy-paste divergence already caused `nbt.rs` to miss the symlink guard and `units/mod.rs` to use a weaker `df` parser.
* **Recommended fix:** Add `impl From<&SshConnectionParams> for SshAuth`, centralize `safe_segment`, `parse_df_avail_kb`, `detect_python3`, and `core::usb::write_verified_file`, and delete duplicates.
* **Tradeoffs / Risks:** Low risk; covered by existing 26 Rust unit tests.
* **Expected impact estimate:** **~250 LOC removed**, unified symlink & `df` safety.
* **Removal Safety:** Safe
* **Reuse Scope:** service-wide (`src-tauri/src/`)

---

#### F-12: Full-View DOM Teardown on Micro-Interactions & Stale UI State on Text Inputs
* **Title:** Full-View DOM Teardown + Stale Probe/Button State on Host/Port Edit
* **Category:** Frontend / Reliability
* **Severity:** Medium
* **Impact:** Scroll/focus preservation, UI correctness
* **Evidence:**
  * `src/views/unitView.ts:197, 392-395, 411-418`: Editing `hostInput` or `portInput` sets `state.probeResult = null` without calling `rerender()`, leaving Step 2's probe badge and Step 4's Install button stale. Conversely, clicking any checkbox/radio destroys the whole view via `clearEl()` (`api.ts:383-387` uses a `while (firstChild) removeChild` loop instead of `node.replaceChildren()`).
  * `src/views/logsView.ts:150-153`: Unthrottled `searchInput` triggers synchronous full-list rebuilds on every keystroke.
* **Why it’s inefficient:** Loses scroll/focus on minor clicks while failing to disable Install immediately when the user edits the target IP.
* **Recommended fix:** Use `node.replaceChildren()` in `clearEl`; debounce `searchInput` by 150 ms; update Step 2/Step 4 controls in place when host/port changes.
* **Tradeoffs / Risks:** None.
* **Expected impact estimate:** Smoother interactions and eliminates stale-button UX bug.
* **Removal Safety:** Safe
* **Reuse Scope:** module (`src/api.ts`, `src/views/{unitView,logsView}.ts`)

---

#### F-13: Bit-by-Bit `posix_cksum`, Unbounded SSH Read Buffers, & Per-Attempt `ssh_config` Allocation
* **Title:** Slow CRC Loop, Unbounded SSH Buffers, and Repeated `ssh_config` Allocations
* **Category:** CPU / Memory / Reliability
* **Severity:** Medium
* **Impact:** CPU usage during uploads/verification, OOM protection
* **Evidence:**
  * `src-tauri/src/core/ssh.rs:394-415`: Bit-by-bit 8-iteration loop per byte in `posix_cksum`.
  * `src-tauri/src/core/ssh.rs:248-259, 363-373`: Unbounded `stdout`/`stderr`/`buf` `Vec<u8>` growth in `exec()` and `download_bytes()`.
  * `src-tauri/src/core/ssh.rs:66-123, 166`: Rebuilds `Preferred` `Vec`s and `Arc<client::Config>` on every profile attempt.
* **Why it’s inefficient:** Bit-by-bit CRC is ~10× slower than a 256-entry `const` lookup table; unbounded buffers risk OOM on runaway remote output.
* **Recommended fix:** Use a 256-entry `const` CRC-32 lookup table; cap `exec` output (e.g., 16 MB) and `download_bytes` (e.g., 256 MB); cache the 3 SSH `Arc<client::Config>` profiles in `OnceLock`.
* **Tradeoffs / Risks:** None.
* **Expected impact estimate:** **8–16× faster** `posix_cksum`; bounded memory under remote faults.
* **Removal Safety:** Safe
* **Reuse Scope:** local file (`src-tauri/src/core/ssh.rs`)

---

#### F-14: Dead Code, Unused Dependencies, and Uncleaned Dev/Update Handles (**Dead Code**)
* **Title:** Dead Code, Unused Crates/Features, and Uncleaned Resource Handles
* **Category:** Build / Memory / Maintainability
* **Severity:** Low
* **Impact:** Compile time, binary/bundle cleanliness, zero leak under HMR/update checks
* **Evidence:**
  * **Backend Dead Code:** `thiserror = "2"` in `src-tauri/Cargo.toml:40` (completely unused); `LogLevel::Debug` in `src-tauri/src/core/logger.rs:19` (never constructed); `let _ = sub_meta;` in `src-tauri/src/units/cic.rs:640`; unused `tokio` `"fs"`/`"io-util"` and `reqwest` `"stream"` features (`Cargo.toml:25-26`, unless adopted by F-04/F-05).
  * **Frontend Dead Code:** Unused i18n keys in `src/i18n.ts`: `badgeOnline` (`:28,:252`), `badgeOffline` (`:29,:253`), `packageSelectLabel` (`:89,:313`), `usbRequiredHint` (`:127,:351`). Unused CSS in `src/styles.css`: `.form-grid-3` (`:405-409,:766`), `--radius-lg` (`:41`). Redundant exports in `src/api.ts`: `TestingStatus`, `ReleaseAssetInfo`, `ReleaseListResponse`, `CicStickLogFile`. Redundant ternary `unit === "entrynav2" ? 22 : 22` (`unitView.ts:91`). Stale fallback version `"0.1.0-beta.1"` (`aboutView.ts:153`).
  * **Resource Hygiene:** `src/main.ts:178,199` ignores `UnlistenFn` / `onLangChange` cleanup (leaks duplicate listeners on Vite HMR); `src/views/aboutView.ts:207` overwrites `state.update` without calling `state.update?.close()`.
* **Why it’s inefficient:** Extra proc-macro compilation (`thiserror-impl`) on every clean/CI build, dead code maintenance noise, and minor handle leaks.
* **Recommended fix:** Remove unused crate/keys/CSS/exports, call `state.update?.close()` before re-checking updates, and register `import.meta.hot?.dispose` cleanup in `src/main.ts`.
* **Tradeoffs / Risks:** None.
* **Expected impact estimate:** Faster clean Rust builds (skips `thiserror` + `thiserror-impl`) and cleaner codebase.
* **Removal Safety:** Safe
* **Reuse Scope:** local files

---

### 3) Quick Wins (Do First)

1. **In-place sidebar log badge + batched `logsView` prepend (F-01):** ~30 min — eliminates the biggest runtime UI freeze.
2. **Client-side channel filtering + single shared `reqwest::Client` in `AppState` (F-02, F-03):** ~45 min — eliminates redundant TLS handshakes and prevents GitHub 60 req/hr exhaustion.
3. **Persistent log `File` handle in `Logger` (F-06):** ~15 min — removes per-line open/close syscalls and fixes write interleaving.
4. **Add `tokio::time::timeout` to `SshSession::upload_verified` + `OnceLock` SSH configs + `const` CRC table (F-07, F-13):** ~30 min — prevents ENET hangs and speeds up checksums ~10×.
5. **Remove `thiserror = "2"` and dead frontend keys/CSS + `node.replaceChildren()` (F-12, F-14):** ~15 min — immediate build & code hygiene win.

---

### 4) Deeper Optimizations (Do Next)

1. **Streaming downloads + streaming archive extraction by path with move-only validation (F-04, F-05):** Cuts peak RAM by 60–75% and removes all blocking I/O from Tokio workers.
2. **GitHub ETag (`If-None-Match`) cache in `AppState` + explicit HTTP 403 rate-limit surfacing (F-02):** Makes release browsing near-instant and quota-safe.
3. **Concurrent ENET/ARP port discovery & single-socket HSFZ VIN+SVK read + parallel macOS `diskutil info` (F-09):** Cuts discovery wait from ~3 s to <500 ms.
4. **Extract shared frontend components (`usbPicker`, `releasePicker`, `banners`, `filePicker`) & shared Rust unit utilities (`From<&SshConnectionParams>`, `write_verified_file`, `parse_df_avail_kb`) (F-10, F-11):** Removes ~750 LOC of duplication and closes the missing symlink check in `nbt.rs`.
5. **Combine SSH upload channels (`mkdir && cat`, optional octal mode) (F-08):** Cuts SSH channel round-trips per install by 35–50%.

---

### 5) Validation Plan

* **Frontend Benchmarks & Profiling:**
  * Emit 1,000 synthetic `"log-entry"` events in 2 seconds while on the Logs tab and record Chrome/WebKit DevTools **Performance** trace: compare scripting/layout time (target: <16 ms/frame vs >500 ms before) and confirm `<input type="search">` retains focus.
  * Toggle Stable/Beta/Pre-release 10 times on EntryNav2 and verify Network/IPC log shows **1** `fetch_releases_cmd` call instead of 11.
* **Backend Benchmarks & Profiling:**
  * Measure peak RSS (`/usr/bin/time -l` on macOS) while downloading and validating a ~50 MB archive before vs after streaming (target: <40 MB RSS delta vs >150 MB before).
  * Time `discover_head_units()` with 4 unreachable IPs (target: ~400 ms concurrent vs ~2.8 s sequential).
  * Benchmark `posix_cksum` on a 10 MB buffer (`cargo test --release -- --nocapture`) before vs after lookup table (target: >10× speedup).
* **Correctness Regression Tests:**
  * Run `npm run build` (`tsc --noEmit && vite build`) and `cd src-tauri && cargo test --locked` (all 26+ unit tests).
  * Add unit tests for: ETag 304 cache hit in `releases/mod.rs`, streaming `download_verified` hash mismatch cleanup (ensuring `.part` is removed), `posix_cksum` table equivalence against standard vectors, and `write_verified_file` symlink rejection in `nbt.rs`.

---

### 6) Optimized Code / Patch (Reference Snippets — Not Applied)

#### A. Shared `reqwest::Client` & Streaming `download_verified` (`src-tauri/src/core/http.rs`)
```rust
use tokio::io::AsyncWriteExt;

pub fn build_http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(concat!(
            "idrive-installer/",
            env!("CARGO_PKG_VERSION"),
            " (https://github.com/koraykarcan/idrive-installer)"
        ))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {e}"))
}

// In download_verified(client: &reqwest::Client, url: &str, dest_path: &Path, expected_sha256: Option<&str>):
let mut tmp_name = dest_path.as_os_str().to_os_string();
tmp_name.push(".part");
let tmp = PathBuf::from(tmp_name);

let mut file = tokio::fs::File::create(&tmp).await.map_err(|e| e.to_string())?;
let mut hasher = Sha256::new();
let mut resp = resp;
while let Some(chunk) = resp.chunk().await.map_err(|e| {
    let _ = std::fs::remove_file(&tmp);
    format!("Stream error from {url}: {e}")
})? {
    hasher.update(&chunk);
    file.write_all(&chunk).await.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Write error on {}: {e}", tmp.display())
    })?;
}
file.flush().await.map_err(|e| e.to_string())?;
drop(file);
let actual_hash = hex::encode(hasher.finalize());
```
*Changed:* Reuses a pooled client, streams chunks directly to disk while hashing (O(1) RAM), avoids `.tar.gz`/`.tar.xz` `.part` collisions, and cleans up `.part` on failure.

#### B. Table-Driven `posix_cksum` (`src-tauri/src/core/ssh.rs`)
```rust
const POSIX_CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = (i as u32) << 24;
        let mut b = 0;
        while b < 8 {
            crc = if (crc & 0x8000_0000) != 0 { (crc << 1) ^ 0x04C1_1DB7 } else { crc << 1 };
            b += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

pub fn posix_cksum(data: &[u8]) -> u32 {
    let mut crc: u32 = 0;
    for &b in data {
        crc = (crc << 8) ^ POSIX_CRC_TABLE[((crc >> 24) as u8 ^ b) as usize];
    }
    let mut n = data.len();
    while n > 0 {
        let b = (n & 0xFF) as u8;
        crc = (crc << 8) ^ POSIX_CRC_TABLE[((crc >> 24) as u8 ^ b) as usize];
        n >>= 8;
    }
    !crc
}
```
*Changed:* Replaces 8-iteration bit loop per byte with 1 table lookup per byte (~10× faster, zero runtime init cost).

#### C. Persistent Log File Handle (`src-tauri/src/core/logger.rs`)
```rust
struct LoggerInner {
    entries: VecDeque<LogEntry>,
    file: Option<std::fs::File>,
}
// Open file once in Logger::new(); inside Logger::log(), lock LoggerInner once,
// write formatted line to `inner.file`, push to `inner.entries`, then drop lock before emitting Tauri event.
```
*Changed:* Eliminates per-line `open`/`close` syscalls and guarantees atomic line ordering.

#### D. Batched In-Place Log Updates (`src/main.ts` + `src/views/sidebar.ts`)
```ts
// In sidebar.ts: expose updateSidebarLogCount(count: number) updating a cached badgeEl.textContent
// In main.ts:
let pendingLogs: LogEntry[] = [];
let flushScheduled = false;
subscribeLogEntries((entry) => {
  pendingLogs.push(entry);
  if (!flushScheduled) {
    flushScheduled = true;
    requestAnimationFrame(() => {
      flushScheduled = false;
      const batch = pendingLogs;
      pendingLogs = [];
      for (const e of batch) {
        if (allLogs.length >= MAX_CLIENT_LOGS) allLogs.shift();
        allLogs.push(e);
      }
      updateSidebarLogCount(allLogs.length);
      if (activeTab === "logs") appendLogsInPlace(batch);
    });
  }
});
```
*Changed:* Collapses burst log events to at most 1 DOM update per animation frame, never destroys the sidebar or the Logs filter inputs, and prepends only new rows.
