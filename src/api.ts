import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { relaunch } from "@tauri-apps/plugin-process";

export type UnitFamily = "entrynav2" | "nbt" | "nbtevo" | "nbtevo_id4" | "cic";
type TestingStatus = "beta";
export type PackageFeature = "carplay" | "android_auto";
export type ReleaseChannel = "stable" | "beta" | "prerelease";
export type LogLevel = "info" | "warn" | "error" | "success" | "debug";

export interface AppInfo {
  version: string;
  repo: string;
  os: string;
  arch: string;
  log_file: string;
  cache_dir: string;
}

export interface PackageCatalogItem {
  id: string;
  unit: UnitFamily;
  features: PackageFeature[];
  name: string;
  repo: string;
  author: string;
  license: string;
  transport: string;
  testing_status: TestingStatus;
  asset_extensions: string[];
  asset_include_hints: string[];
  asset_exclude_hints: string[];
}

export interface LogEntry {
  timestamp: string;
  level: LogLevel;
  source: string;
  message: string;
}

/** `not_ssh`: the port is open, but no SSH server answers on it. `refused`: a device is there, the port is closed. */
export type PortState = "no_answer" | "refused" | "not_ssh" | "ssh";

/** How far the way to the head unit works. */
export type ConnectionState = "no_adapter" | "no_answer" | "gateway_only" | "ssh_closed" | "ready";

export interface Discovery {
  state: ConnectionState;
  /** Every address that answered, also those without SSH. */
  units: DiscoveredUnit[];
}

export interface DiscoveredUnit {
  ip: string;
  source: string;
  gateway_ip: string | null;
  /** The ports on which SSH answers. */
  ssh_ports_open: number[];
  ports: { port: number; state: PortState }[];
  vin: string | null;
  svk_swfl: string[];
}

export interface UsbDrive {
  id: string;
  label: string;
  mount_point: string;
  filesystem: string;
  size_bytes: number;
  is_fat32: boolean;
}

interface ReleaseAssetInfo {
  name: string;
  download_url: string;
  size: number;
  /** What the project published; null means that the file cannot be verified. */
  sha256: string | null;
}

export interface ReleaseInfo {
  package_id: string;
  repo: string;
  tag_name: string;
  name: string;
  published_at: string;
  channel: ReleaseChannel;
  html_url: string;
  notes: string;
  asset: ReleaseAssetInfo;
  uninstall_asset?: ReleaseAssetInfo | null;
  cached_locally: boolean;
  /** The release to preselect: stable, or the first one that is safe. */
  recommended: boolean;
  cached_path: string | null;
}

interface ReleaseListResponse {
  releases: ReleaseInfo[];
  offline: boolean;
}

export interface SshConnectionParams {
  host: string;
  port: number;
  user: string;
  password: string;
  expected_host_key: string | null;
}

export interface UnitProbeResult {
  detected_unit: UnitFamily | null;
  matches_expected: boolean;
  os_info: string;
  arch: string;
  host_key_fingerprint: string;
  free_space_mb: number | null;
  existing_install: string | null;
  warnings: string[];
  details: string[];
}

export interface OperationResult {
  success: boolean;
  message: string;
  verified: boolean;
  requires_reboot: boolean;
  host_key_fingerprint: string | null;
  details: string[];
}

/** "unknown" means that the head unit did not say. It must never be shown like "ok". */
export type CheckState = "ok" | "problem" | "unknown" | "note";

export interface CheckItem {
  state: CheckState;
  text: string;
  action: string | null;
}

/** Moves the start entry of the SSH unlock file on an NBT aside, or puts it back. */
export type OnlineStep = "fix" | "undo";

export interface NbtCheckReport {
  state: CheckState;
  summary: string;
  items: CheckItem[];
  /** What the app can do about the SSH unlock file that blocks the BMW online services. */
  online_step: OnlineStep | null;
  host_key_fingerprint: string;
}

export interface SavedUnitLogs {
  /** False: some logs are there but not in the archive, see `missing`. */
  complete: boolean;
  message: string;
  missing: Array<{ name: string; reason: string }>;
  host_key_fingerprint: string;
}

export interface CicStickReport {
  has_install_log: boolean;
  status_summary: string;
  /** File name and content. */
  log_files: Array<[string, string]>;
}

// --- Tauri Command Wrappers ---

export function getAppInfo(): Promise<AppInfo> {
  return invoke<AppInfo>("get_app_info");
}

export function getCatalog(): Promise<PackageCatalogItem[]> {
  return invoke<PackageCatalogItem[]>("get_catalog");
}

export function getLogs(): Promise<LogEntry[]> {
  return invoke<LogEntry[]>("get_logs");
}

export function clearLogs(): Promise<void> {
  return invoke<void>("clear_logs");
}

export function saveLogsToFile(path: string): Promise<string> {
  return invoke<string>("save_logs_to_file", { path });
}

export function discoverUnits(): Promise<Discovery> {
  return invoke<Discovery>("discover_units_cmd");
}

const RELEASES_TTL_MS = 5 * 60 * 1000;
const USB_TTL_MS = 10 * 1000;

const releasesCache = new Map<
  string,
  { data: ReleaseListResponse; expiresAt: number }
>();
const releasesInFlight = new Map<string, Promise<ReleaseListResponse>>();

let usbCache: { data: UsbDrive[]; expiresAt: number } | null = null;
let usbInFlight: Promise<UsbDrive[]> | null = null;

export function listUsbDrives(forceRefresh = false): Promise<UsbDrive[]> {
  if (!forceRefresh) {
    if (usbCache && usbCache.expiresAt > Date.now()) {
      return Promise.resolve(usbCache.data);
    }
    if (usbInFlight) return usbInFlight;
  }
  const promise = invoke<UsbDrive[]>("list_usb_drives_cmd")
    .then((drives) => {
      usbCache = { data: drives, expiresAt: Date.now() + USB_TTL_MS };
      return drives;
    })
    .finally(() => {
      if (usbInFlight === promise) {
        usbInFlight = null;
      }
    });
  usbInFlight = promise;
  return promise;
}

export function ejectUsbDrive(mountOrId: string): Promise<string> {
  return invoke<string>("eject_usb_drive_cmd", { mountOrId }).then((res) => {
    usbCache = null;
    return res;
  });
}

export function fetchReleases(
  packageId: string,
  forceRefresh = false
): Promise<ReleaseListResponse> {
  if (!forceRefresh) {
    const cached = releasesCache.get(packageId);
    if (cached && cached.expiresAt > Date.now()) {
      return Promise.resolve(cached.data);
    }
    const inflight = releasesInFlight.get(packageId);
    if (inflight) return inflight;
  }
  const promise = invoke<ReleaseListResponse>("fetch_releases_cmd", {
    packageId,
    includeStable: true,
    includeBeta: true,
    includePrerelease: true,
  })
    .then((resp) => {
      releasesCache.set(packageId, {
        data: resp,
        expiresAt: Date.now() + RELEASES_TTL_MS,
      });
      return resp;
    })
    .finally(() => {
      if (releasesInFlight.get(packageId) === promise) {
        releasesInFlight.delete(packageId);
      }
    });
  releasesInFlight.set(packageId, promise);
  return promise;
}

export interface DownloadedRelease {
  path: string;
  /** Whether the file was compared with a digest that its project published. */
  verified: boolean;
}

export function downloadRelease(release: ReleaseInfo): Promise<DownloadedRelease> {
  return invoke<DownloadedRelease>("download_release_cmd", { release });
}

export function probeUnit(
  params: SshConnectionParams,
  expectedUnit: UnitFamily
): Promise<UnitProbeResult> {
  return invoke<UnitProbeResult>("probe_unit_cmd", { params, expectedUnit });
}

/** Read-only: asks the head unit what it is, for users who do not know. */
export function identifyUnit(params: SshConnectionParams): Promise<UnitProbeResult> {
  return invoke<UnitProbeResult>("identify_unit_cmd", { params });
}

/** Read-only: what of CarPlay / Android Auto works on an NBT and what does not. */
export function checkNbt(params: SshConnectionParams): Promise<NbtCheckReport> {
  return invoke<NbtCheckReport>("check_nbt_cmd", { params });
}

export function makeNbtSshPermanent(params: SshConnectionParams): Promise<OperationResult> {
  return invoke<OperationResult>("make_nbt_ssh_permanent_cmd", { params });
}

export function switchNbtOnline(params: SshConnectionParams, step: OnlineStep): Promise<OperationResult> {
  return invoke<OperationResult>("switch_nbt_online_cmd", { params, step });
}

/** Read-only on the head unit. Writes a zip without personal data to `path` on this computer. */
export function saveUnitLogs(
  params: SshConnectionParams,
  unit: UnitFamily,
  path: string
): Promise<SavedUnitLogs> {
  return invoke<SavedUnitLogs>("save_unit_logs_cmd", { params, unit, path });
}

export function installSshPackage(
  params: SshConnectionParams,
  unit: UnitFamily,
  packageId: string,
  release: ReleaseInfo
): Promise<OperationResult> {
  return invoke<OperationResult>("install_ssh_package_cmd", {
    params,
    unit,
    packageId,
    release,
  });
}

export function uninstallSshPackage(
  params: SshConnectionParams,
  unit: UnitFamily,
  packageId: string,
  release: ReleaseInfo | null
): Promise<OperationResult> {
  return invoke<OperationResult>("uninstall_ssh_package_cmd", {
    params,
    unit,
    packageId,
    release,
  });
}

export function rebootUnit(
  params: SshConnectionParams | null,
  unit: UnitFamily,
  gatewayIp: string | null
): Promise<OperationResult> {
  return invoke<OperationResult>("reboot_unit_cmd", { params, unit, gatewayIp });
}

export function prepareNbtUsb(
  release: ReleaseInfo,
  usbMount: string
): Promise<OperationResult> {
  return invoke<OperationResult>("prepare_nbt_usb_cmd", { release, usbMount });
}

/** Adds the empty file that keeps CarPlay / Android Auto off while the stick is in the car. */
export function writeNbtOffStick(usbMount: string): Promise<OperationResult> {
  return invoke<OperationResult>("write_nbt_off_stick_cmd", { usbMount });
}

export type CicStickMode = "install" | "update" | "uninstall";

export function prepareCicUsb(
  packageId: string,
  release: ReleaseInfo,
  usbMount: string,
  certPath: string | null,
  keyPath: string | null,
  mode: CicStickMode
): Promise<OperationResult> {
  return invoke<OperationResult>("prepare_cic_usb_cmd", {
    packageId,
    release,
    usbMount,
    certPath,
    keyPath,
    mode,
  });
}

export function readCicUsbLogs(usbMount: string): Promise<CicStickReport> {
  return invoke<CicStickReport>("read_cic_usb_logs_cmd", { usbMount });
}

export function writeNbtSshUsb(
  binPath: string,
  usbMount: string
): Promise<OperationResult> {
  return invoke<OperationResult>("write_nbt_ssh_usb_cmd", {
    binPath,
    usbMount,
  });
}

export function launchBavarianSsh(): Promise<OperationResult> {
  return invoke<OperationResult>("launch_bavarian_ssh_cmd");
}

export function launchXayanixEvoSsh(
  gatewayOverride: string | null
): Promise<OperationResult> {
  return invoke<OperationResult>("launch_xayanix_evo_ssh_cmd", {
    gatewayOverride,
  });
}

export function openIdriveDeck(): Promise<OperationResult> {
  return invoke<OperationResult>("open_idrivedeck_cmd");
}

/** "lost": it did not end with Quit, so what it started may still be running on the head unit. */
export function getIdriveDeckState(): Promise<"open" | "lost" | "closed"> {
  return invoke<"open" | "lost" | "closed">("idrivedeck_state_cmd");
}

// --- Events & Plugins ---

export function subscribeLogEntries(
  handler: (entry: LogEntry) => void
): Promise<UnlistenFn> {
  return listen<LogEntry>("log-entry", (event) => {
    if (event.payload) {
      handler(event.payload);
    }
  });
}

export async function pickFile(
  title: string,
  filters?: Array<{ name: string; extensions: string[] }>
): Promise<string | null> {
  const result = await open({
    title,
    multiple: false,
    directory: false,
    filters,
  });
  return typeof result === "string" ? result : null;
}

export async function pickSaveLogPath(defaultName: string): Promise<string | null> {
  const result = await save({
    defaultPath: defaultName,
    filters: [{ name: "Log Files", extensions: ["log", "txt"] }],
  });
  return typeof result === "string" ? result : null;
}

export async function pickSaveZipPath(defaultName: string): Promise<string | null> {
  const result = await save({
    defaultPath: defaultName,
    filters: [{ name: "ZIP", extensions: ["zip"] }],
  });
  return typeof result === "string" ? result : null;
}

const ALLOWED_EXTERNAL_HOSTS = new Set(["github.com", "ssh.bavarian-aa.uk"]);

export function openExternalUrl(url: string): Promise<void> {
  const parsed = new URL(url);
  if (parsed.protocol !== "https:" || !ALLOWED_EXTERNAL_HOSTS.has(parsed.hostname)) {
    return Promise.reject(new Error(`Blocked untrusted external URL: ${url}`));
  }
  return openUrl(parsed.toString());
}

export interface AppUpdateInfo {
  version: string;
  notes: string | null;
}

export function checkForAppUpdate(): Promise<AppUpdateInfo | null> {
  return invoke<AppUpdateInfo | null>("check_app_update_cmd");
}

export function installAppUpdate(): Promise<void> {
  return invoke<void>("install_app_update_cmd");
}

export function relaunchApp(): Promise<void> {
  return relaunch();
}

// --- Safe Formatting & DOM Utilities ---

export function formatError(err: unknown): string {
  if (typeof err === "string") return err;
  if (err instanceof Error) return err.message;
  try {
    return JSON.stringify(err);
  } catch {
    return String(err);
  }
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let val = bytes;
  let idx = 0;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx++;
  }
  return idx === 0 ? `${val} B` : `${val.toFixed(1)} ${units[idx]}`;
}

export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  opts?: {
    className?: string;
    text?: string;
    id?: string;
    attrs?: Record<string, string>;
  },
  children?: Array<Node | string | null | undefined>
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (opts?.className) node.className = opts.className;
  if (opts?.id) node.id = opts.id;
  if (opts?.text !== undefined) node.textContent = opts.text;
  if (opts?.attrs) {
    for (const [k, v] of Object.entries(opts.attrs)) {
      node.setAttribute(k, v);
    }
  }
  if (children) {
    for (const child of children) {
      if (child === null || child === undefined) continue;
      if (typeof child === "string") {
        node.appendChild(document.createTextNode(child));
      } else {
        node.appendChild(child);
      }
    }
  }
  return node;
}

export function clearEl(node: HTMLElement): void {
  node.replaceChildren();
}
