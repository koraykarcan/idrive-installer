/// <reference types="vite/client" />
import "./styles.css";
import type { UnlistenFn } from "@tauri-apps/api/event";
import {
  el,
  getAppInfo,
  getCatalog,
  getLogs,
  subscribeLogEntries,
  type AppInfo,
  type LogEntry,
  type PackageCatalogItem,
  type UnitFamily,
} from "./api";
import { getLang, onLangChange, t } from "./i18n";
import {
  createAboutViewState,
  renderAboutView,
  type AboutViewState,
} from "./views/aboutView";
import {
  createCicViewState,
  renderCicView,
  type CicViewState,
} from "./views/cicView";
import {
  createExtraAppsViewState,
  renderExtraAppsView,
  type ExtraAppsViewState,
} from "./views/extraAppsView";
import { renderGuideView, type GuideViewState } from "./views/guideView";
import {
  createIdentifyViewState,
  renderIdentifyView,
  type IdentifyViewState,
  type UnitConnection,
} from "./views/identifyView";
import {
  appendLogsInPlace,
  createLogsViewState,
  renderLogsView,
  type LogsViewState,
} from "./views/logsView";
import {
  renderSidebar,
  updateSidebarLogCount,
  type NavTab,
  type ThemeMode,
} from "./views/sidebar";
import {
  createSshOpenViewState,
  renderSshOpenView,
  type SshOpenViewState,
} from "./views/sshOpenView";
import {
  applyConnection,
  createUnitViewState,
  isBusyElsewhere,
  renderUnitView,
  type SshUnitFamily,
  type UnitViewState,
} from "./views/unitView";

const THEME_STORAGE_KEY = "idrive-installer-theme";
const LAST_UNIT_STORAGE_KEY = "idrive-installer-last-unit";
const MAX_CLIENT_LOGS = 5000;
const UNIT_TABS: readonly UnitFamily[] = ["entrynav2", "nbt", "nbtevo", "nbtevo_id4", "cic"];

/** Opens the page of the unit used last time; new users start by finding out which one they have. */
function loadInitialTab(): NavTab {
  try {
    const saved = localStorage.getItem(LAST_UNIT_STORAGE_KEY);
    return UNIT_TABS.find((u) => u === saved) ?? "identify";
  } catch {
    return "identify";
  }
}

function rememberUnit(tab: NavTab): void {
  if (!UNIT_TABS.some((u) => u === tab)) return;
  try {
    localStorage.setItem(LAST_UNIT_STORAGE_KEY, tab);
  } catch {
    // ignore storage errors
  }
}

function loadInitialTheme(): ThemeMode {
  try {
    const saved = localStorage.getItem(THEME_STORAGE_KEY);
    if (saved === "light" || saved === "dark") return saved;
  } catch {
    // ignore storage errors
  }
  if (
    typeof window !== "undefined" &&
    window.matchMedia &&
    window.matchMedia("(prefers-color-scheme: dark)").matches
  ) {
    return "dark";
  }
  return "light";
}

function applyTheme(theme: ThemeMode): void {
  document.documentElement.setAttribute("data-theme", theme);
  try {
    localStorage.setItem(THEME_STORAGE_KEY, theme);
  } catch {
    // ignore storage errors
  }
}

interface AppControllerState {
  activeTab: NavTab;
  theme: ThemeMode;
  appInfo: AppInfo | null;
  catalog: PackageCatalogItem[];
  logs: LogEntry[];
  identifyState: IdentifyViewState;
  guideState: GuideViewState;
  unitStates: Record<SshUnitFamily, UnitViewState>;
  cicState: CicViewState;
  sshOpenState: SshOpenViewState;
  extraAppsState: ExtraAppsViewState;
  logsState: LogsViewState;
  aboutState: AboutViewState;
}

async function bootstrap(): Promise<void> {
  const mount = document.getElementById("app");
  if (!mount) return;

  document.documentElement.lang = getLang();

  const initialTheme = loadInitialTheme();
  applyTheme(initialTheme);

  const state: AppControllerState = {
    activeTab: loadInitialTab(),
    theme: initialTheme,
    appInfo: null,
    catalog: [],
    logs: [],
    identifyState: createIdentifyViewState(),
    guideState: { unit: null },
    unitStates: {
      entrynav2: createUnitViewState("entrynav2", "entrynav2_carplay"),
      nbt: createUnitViewState("nbt", "nbt_valinet"),
      nbtevo: createUnitViewState("nbtevo", "nbtevo_carplay_adv"),
      nbtevo_id4: createUnitViewState("nbtevo_id4", "nbtevo_id4_aacp"),
    },
    cicState: createCicViewState(),
    sshOpenState: createSshOpenViewState(),
    extraAppsState: createExtraAppsViewState(),
    logsState: createLogsViewState(),
    aboutState: createAboutViewState(),
  };

  const sidebarEl = el("aside", {
    className: "sidebar",
    attrs: { "aria-label": t("navAria") },
  });
  const mainEl = el("main", { className: "main-content" });
  const shell = el("div", { className: "app-shell" }, [sidebarEl, mainEl]);
  mount.appendChild(shell);

  const selectTab = (tab: NavTab): void => {
    if (state.activeTab === tab) return;
    state.activeTab = tab;
    rememberUnit(tab);
    renderAll();
    mainEl.scrollTop = 0;
  };

  const openUnit = (unit: UnitFamily, connection?: UnitConnection): void => {
    if (connection && unit !== "cic") {
      applyConnection(state.unitStates[unit], connection);
    }
    selectTab(unit);
  };

  const openGuide = (unit?: UnitFamily): void => {
    if (unit) state.guideState.unit = unit;
    selectTab("guide");
  };

  const renderSidebarOnly = (): void => {
    sidebarEl.setAttribute("aria-label", t("navAria"));
    renderSidebar(sidebarEl, {
      activeTab: state.activeTab,
      theme: state.theme,
      catalog: state.catalog,
      logCount: state.logs.length,
      onSelectTab: selectTab,
      onToggleTheme: () => {
        state.theme = state.theme === "dark" ? "light" : "dark";
        applyTheme(state.theme);
        renderSidebarOnly();
      },
    });
  };

  let pendingLogs: LogEntry[] = [];
  let rafId: number | null = null;
  let unlistenLogs: UnlistenFn | null = null;

  let rendering = false;
  let renderAgain = false;

  // A view may ask for a new render while it is being built (for example when it starts loading
  // releases). Running that one inside the first would put the page on screen twice.
  const renderMainOnly = (): void => {
    if (rendering) {
      renderAgain = true;
      return;
    }
    rendering = true;
    try {
      do {
        renderAgain = false;
        renderActiveView();
      } while (renderAgain);
    } finally {
      rendering = false;
    }
  };

  const renderActiveView = (): void => {
    switch (state.activeTab) {
      case "identify":
        renderIdentifyView(
          mainEl,
          state.identifyState,
          {
            onOpenUnit: openUnit,
            onOpenSshHelp: () => selectTab("ssh_open"),
            onOpenGuide: () => openGuide(),
            knownHostKey: (host) =>
              Object.values(state.unitStates).find(
                (u) => u.host.trim() === host && u.expectedHostKey.trim()
              )?.expectedHostKey.trim() ?? null,
          },
          renderMainOnly
        );
        break;
      case "guide":
        renderGuideView(
          mainEl,
          state.guideState,
          { onOpenUnit: openUnit, onIdentify: () => selectTab("identify") },
          renderMainOnly
        );
        break;
      case "entrynav2":
      case "nbt":
      case "nbtevo":
      case "nbtevo_id4": {
        const unit = state.activeTab;
        renderUnitView(
          mainEl,
          state.unitStates[unit],
          state.catalog,
          {
            onOpenUnit: openUnit,
            onIdentify: () => selectTab("identify"),
            onOpenGuide: () => openGuide(unit),
            onOpenExtraApps: () => selectTab("extra_apps"),
            busyElsewhere: isBusyElsewhere(unit, Object.values(state.unitStates)),
          },
          renderMainOnly
        );
        break;
      }
      case "cic":
        renderCicView(mainEl, state.cicState, state.catalog, renderMainOnly, () => openGuide("cic"));
        break;
      case "ssh_open":
        renderSshOpenView(mainEl, state.sshOpenState, state.unitStates.nbt, () => openGuide(), renderMainOnly);
        break;
      case "extra_apps":
        renderExtraAppsView(mainEl, state.appInfo, state.extraAppsState, renderMainOnly);
        break;
      case "logs":
        renderLogsView(
          mainEl,
          state.logs,
          state.logsState,
          () => {
            pendingLogs = [];
            if (rafId !== null) {
              cancelAnimationFrame(rafId);
              rafId = null;
            }
            state.logs = [];
            updateSidebarLogCount(0);
            renderMainOnly();
          },
          renderMainOnly
        );
        break;
      case "about":
        renderAboutView(mainEl, state.appInfo, state.aboutState, renderMainOnly);
        break;
    }
  };

  const renderAll = (): void => {
    renderSidebarOnly();
    renderMainOnly();
  };

  const unsubLang = onLangChange(() => {
    renderAll();
  });

  import.meta.hot?.dispose(() => {
    unsubLang();
    unlistenLogs?.();
    if (rafId !== null) {
      cancelAnimationFrame(rafId);
      rafId = null;
    }
  });

  // Initial render before async Tauri IPC finishes
  renderAll();

  // Load initial backend data in parallel
  const [infoRes, catRes, logsRes] = await Promise.allSettled([
    getAppInfo(),
    getCatalog(),
    getLogs(),
  ]);

  if (infoRes.status === "fulfilled") state.appInfo = infoRes.value;
  if (catRes.status === "fulfilled") state.catalog = catRes.value;
  if (logsRes.status === "fulfilled") state.logs = logsRes.value;
  renderAll();

  // Subscribe to live log events from Rust backend (batched per animation frame)
  try {
    unlistenLogs = await subscribeLogEntries((entry) => {
      pendingLogs.push(entry);
      if (rafId === null) {
        rafId = requestAnimationFrame(() => {
          rafId = null;
          const batch = pendingLogs;
          pendingLogs = [];
          if (batch.length === 0) return;
          for (const e of batch) {
            state.logs.push(e);
          }
          if (state.logs.length > MAX_CLIENT_LOGS) {
            state.logs.splice(0, state.logs.length - MAX_CLIENT_LOGS);
          }
          updateSidebarLogCount(state.logs.length);
          if (state.activeTab === "logs") {
            appendLogsInPlace(batch);
          }
        });
      }
    });
  } catch {
    // Non-Tauri browser preview fallback: ignore event listener failure
  }
}

void bootstrap();
