import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";

export type UnitFamily = "entrynav2" | "nbt" | "nbtevo" | "cic";
export type TestingStatus = "beta" | "untested_in_car";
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

export interface DiscoveredUnit {
  ip: string;
  source: string;
  gateway_ip: string | null;
  ssh_ports_open: number[];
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

export interface ReleaseAssetInfo {
  name: string;
  download_url: string;
  size: number;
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
  cached_locally: boolean;
  cached_path: string | null;
}

export interface ReleaseListResponse {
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

export interface CicStickLogFile {
  name?: string;
  filename?: string;
  path?: string;
  content?: string;
}

export interface CicStickReport {
  mount_point?: string;
  summary?: string;
  found_files?: string[];
  files?: CicStickLogFile[];
  logs?: Array<CicStickLogFile | string>;
  raw_text?: string;
  [key: string]: unknown;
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

export function discoverUnits(): Promise<DiscoveredUnit[]> {
  return invoke<DiscoveredUnit[]>("discover_units_cmd");
}

export function listUsbDrives(): Promise<UsbDrive[]> {
  return invoke<UsbDrive[]>("list_usb_drives_cmd");
}

export function ejectUsbDrive(mountOrId: string): Promise<string> {
  return invoke<string>("eject_usb_drive_cmd", { mountOrId });
}

export function fetchReleases(
  packageId: string,
  includeStable: boolean,
  includeBeta: boolean,
  includePrerelease: boolean
): Promise<ReleaseListResponse> {
  return invoke<ReleaseListResponse>("fetch_releases_cmd", {
    packageId,
    includeStable,
    includeBeta,
    includePrerelease,
  });
}

export function downloadRelease(release: ReleaseInfo): Promise<string> {
  return invoke<string>("download_release_cmd", { release });
}

export function probeUnit(
  params: SshConnectionParams,
  expectedUnit: UnitFamily
): Promise<UnitProbeResult> {
  return invoke<UnitProbeResult>("probe_unit_cmd", { params, expectedUnit });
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
  packageId: string
): Promise<OperationResult> {
  return invoke<OperationResult>("uninstall_ssh_package_cmd", {
    params,
    unit,
    packageId,
  });
}

export function rebootUnit(
  params: SshConnectionParams | null,
  gatewayIp: string | null
): Promise<OperationResult> {
  return invoke<OperationResult>("reboot_unit_cmd", { params, gatewayIp });
}

export function prepareNbtUsb(
  release: ReleaseInfo,
  usbMount: string
): Promise<OperationResult> {
  return invoke<OperationResult>("prepare_nbt_usb_cmd", { release, usbMount });
}

export function prepareCicUsb(
  packageId: string,
  release: ReleaseInfo,
  usbMount: string,
  certPath: string | null,
  keyPath: string | null,
  uninstallMode: boolean
): Promise<OperationResult> {
  return invoke<OperationResult>("prepare_cic_usb_cmd", {
    packageId,
    release,
    usbMount,
    certPath,
    keyPath,
    uninstallMode,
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

const ALLOWED_EXTERNAL_HOSTS = new Set(["github.com", "ssh.bavarian-aa.uk"]);

export function openExternalUrl(url: string): Promise<void> {
  const parsed = new URL(url);
  if (parsed.protocol !== "https:" || !ALLOWED_EXTERNAL_HOSTS.has(parsed.hostname)) {
    return Promise.reject(new Error(`Blocked untrusted external URL: ${url}`));
  }
  return openUrl(parsed.toString());
}

export function checkForAppUpdate(): Promise<Update | null> {
  return check();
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
  while (node.firstChild) {
    node.removeChild(node.firstChild);
  }
}
