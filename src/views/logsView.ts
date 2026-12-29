import {
  clearEl,
  clearLogs,
  el,
  formatError,
  pickSaveLogPath,
  saveLogsToFile,
  type LogEntry,
  type LogLevel,
} from "../api";
import { backendText } from "../backendText";
import { t } from "../i18n";

const LOG_PAGE_SIZE = 250;
const SEARCH_DEBOUNCE_MS = 150;

export interface LogsViewState {
  levelFilter: "all" | LogLevel;
  searchQuery: string;
  displayLimit: number;
  statusMessage: string | null;
  statusError: string | null;
}

export function createLogsViewState(): LogsViewState {
  return {
    levelFilter: "all",
    searchQuery: "",
    displayLimit: LOG_PAGE_SIZE,
    statusMessage: null,
    statusError: null,
  };
}

interface ActiveLogsViewHandle {
  viewer: HTMLElement;
  state: LogsViewState;
  emptyEl: HTMLElement | null;
  moreRowEl: HTMLElement | null;
  moreBtnEl: HTMLButtonElement | null;
  renderedRows: number;
  totalMatching: number;
  renderListOnly: () => void;
}

let activeLogsView: ActiveLogsViewHandle | null = null;
let searchDebounceTimer: number | null = null;

function badgeClassForLevel(level: LogLevel): string {
  switch (level) {
    case "success":
      return "badge badge-success";
    case "warn":
      return "badge badge-warn";
    case "error":
      return "badge badge-danger";
    case "debug":
      return "badge badge-neutral";
    case "info":
    default:
      return "badge badge-beta";
  }
}

function matchesFilter(entry: LogEntry, state: LogsViewState): boolean {
  if (state.levelFilter !== "all" && entry.level !== state.levelFilter) {
    return false;
  }
  const q = state.searchQuery.trim().toLowerCase();
  if (!q) return true;
  return (
    entry.message.toLowerCase().includes(q) ||
    entry.source.toLowerCase().includes(q) ||
    entry.timestamp.toLowerCase().includes(q)
  );
}

function createLogLine(entry: LogEntry): HTMLElement {
  return el("div", { className: "log-line" }, [
    el("span", { className: "log-ts", text: entry.timestamp }),
    el("span", {
      className: badgeClassForLevel(entry.level),
      text: entry.level.toUpperCase(),
    }),
    el("span", { className: "log-src", text: entry.source }),
    el("span", { className: "log-msg", text: entry.message }),
  ]);
}

function ensureShowMoreFooter(handle: ActiveLogsViewHandle): void {
  const remaining = handle.totalMatching - handle.renderedRows;
  if (remaining <= 0) {
    if (handle.moreRowEl) {
      handle.moreRowEl.remove();
      handle.moreRowEl = null;
      handle.moreBtnEl = null;
    }
    return;
  }

  const label = `${t("logsShowMoreBtn")} (${remaining})`;
  if (handle.moreBtnEl) {
    handle.moreBtnEl.textContent = label;
    return;
  }

  const moreBtn = el("button", {
    className: "btn btn-sm",
    text: label,
    attrs: { type: "button" },
  });
  moreBtn.addEventListener("click", () => {
    handle.state.displayLimit += LOG_PAGE_SIZE;
    handle.renderListOnly();
  });

  const moreRow = el(
    "div",
    {
      className: "btn-row",
      attrs: { style: "padding: 10px; justify-content: center;" },
    },
    [moreBtn]
  );

  handle.moreRowEl = moreRow;
  handle.moreBtnEl = moreBtn;
  handle.viewer.appendChild(moreRow);
}

export function appendLogsInPlace(entries: LogEntry[]): void {
  const handle = activeLogsView;
  if (!handle || !handle.viewer.isConnected || entries.length === 0) return;

  const matching: LogEntry[] = [];
  for (const entry of entries) {
    if (matchesFilter(entry, handle.state)) {
      matching.push(entry);
    }
  }
  if (matching.length === 0) return;

  if (handle.emptyEl) {
    handle.emptyEl.remove();
    handle.emptyEl = null;
  }

  handle.totalMatching += matching.length;

  const limit = handle.state.displayLimit;
  const toInsertCount = Math.min(matching.length, limit);
  const frag = document.createDocumentFragment();
  for (let i = matching.length - 1; i >= matching.length - toInsertCount; i--) {
    frag.appendChild(createLogLine(matching[i]));
  }

  handle.viewer.insertBefore(frag, handle.viewer.firstChild);
  handle.renderedRows += toInsertCount;

  while (handle.renderedRows > limit) {
    const tail = handle.moreRowEl
      ? handle.moreRowEl.previousElementSibling
      : handle.viewer.lastElementChild;
    if (!tail) break;
    tail.remove();
    handle.renderedRows--;
  }

  ensureShowMoreFooter(handle);
}

export function renderLogsView(
  container: HTMLElement,
  logs: LogEntry[],
  state: LogsViewState,
  onLogsCleared: () => void,
  rerender: () => void
): void {
  if (searchDebounceTimer !== null) {
    window.clearTimeout(searchDebounceTimer);
    searchDebounceTimer = null;
  }
  clearEl(container);

  const root = el("div", { className: "view-container" });

  // Header
  const header = el("div", { className: "view-header" }, [
    el("div", { className: "view-title-group" }, [
      el("h1", { text: t("logsTitle") }),
      el("p", { text: t("logsDesc") }),
    ]),
    el("div", { className: "btn-row" }, [
      (() => {
        const saveBtn = el("button", {
          className: "btn btn-primary",
          text: t("logsSaveBtn"),
          attrs: { type: "button" },
        });
        saveBtn.addEventListener("click", async () => {
          state.statusMessage = null;
          state.statusError = null;
          saveBtn.disabled = true;
          try {
            const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
            const path = await pickSaveLogPath(`idrive-installer-${stamp}.log`);
            if (!path) return;
            const saved = await saveLogsToFile(path);
            state.statusMessage = `${t("logsSavedMsg")} ${saved}`;
          } catch (err) {
            state.statusError = formatError(err);
          } finally {
            saveBtn.disabled = false;
          }
          rerender();
        });
        return saveBtn;
      })(),
      (() => {
        const clearBtn = el("button", {
          className: "btn btn-danger",
          text: t("logsClearBtn"),
          attrs: { type: "button" },
        });
        clearBtn.addEventListener("click", async () => {
          state.statusMessage = null;
          state.statusError = null;
          state.displayLimit = LOG_PAGE_SIZE;
          try {
            await clearLogs();
            onLogsCleared();
          } catch (err) {
            state.statusError = formatError(err);
            rerender();
          }
        });
        return clearBtn;
      })(),
    ]),
  ]);
  root.appendChild(header);

  if (state.statusMessage) {
    root.appendChild(
      el("div", { className: "banner banner-success", text: state.statusMessage })
    );
  }
  if (state.statusError) {
    root.appendChild(
      el("div", { className: "banner banner-danger", text: backendText(state.statusError) })
    );
  }

  // Filter Card
  const card = el("section", { className: "card" });

  const filterRow = el("div", { className: "input-row" });

  const levelSelect = el("select", {
    className: "select",
    attrs: { "aria-label": t("logsLevelAria"), style: "max-width: 180px;" },
  });
  const levels: Array<{ value: "all" | LogLevel; label: string }> = [
    { value: "all", label: t("logsFilterAll") },
    { value: "info", label: "INFO" },
    { value: "success", label: "SUCCESS" },
    { value: "warn", label: "WARN" },
    { value: "error", label: "ERROR" },
    { value: "debug", label: "DEBUG" },
  ];
  for (const lvl of levels) {
    const opt = el("option", { text: lvl.label, attrs: { value: lvl.value } });
    if (state.levelFilter === lvl.value) opt.selected = true;
    levelSelect.appendChild(opt);
  }

  const searchInput = el("input", {
    className: "input",
    attrs: {
      type: "search",
      placeholder: t("logsSearchPlaceholder"),
      value: state.searchQuery,
    },
  });

  filterRow.appendChild(levelSelect);
  filterRow.appendChild(searchInput);
  card.appendChild(filterRow);

  const viewer = el("div", {
    className: "log-viewer",
    attrs: { role: "log" },
  });

  const handle: ActiveLogsViewHandle = {
    viewer,
    state,
    emptyEl: null,
    moreRowEl: null,
    moreBtnEl: null,
    renderedRows: 0,
    totalMatching: 0,
    renderListOnly: () => {},
  };

  const renderListOnly = (): void => {
    clearEl(viewer);
    handle.emptyEl = null;
    handle.moreRowEl = null;
    handle.moreBtnEl = null;
    handle.renderedRows = 0;

    const filtered = logs.filter((entry) => matchesFilter(entry, state));
    handle.totalMatching = filtered.length;

    if (filtered.length === 0) {
      const emptyNode = el("div", {
        className: "field-hint",
        text: t("logsEmpty"),
        attrs: { style: "padding: 16px;" },
      });
      handle.emptyEl = emptyNode;
      viewer.appendChild(emptyNode);
      return;
    }

    const visibleCount = Math.min(filtered.length, state.displayLimit);
    const frag = document.createDocumentFragment();
    for (let i = filtered.length - 1; i >= filtered.length - visibleCount; i--) {
      frag.appendChild(createLogLine(filtered[i]));
    }
    viewer.appendChild(frag);
    handle.renderedRows = visibleCount;
    ensureShowMoreFooter(handle);
  };

  handle.renderListOnly = renderListOnly;
  activeLogsView = handle;

  levelSelect.addEventListener("change", () => {
    if (searchDebounceTimer !== null) {
      window.clearTimeout(searchDebounceTimer);
      searchDebounceTimer = null;
    }
    state.levelFilter = levelSelect.value as "all" | LogLevel;
    state.displayLimit = LOG_PAGE_SIZE;
    renderListOnly();
  });

  searchInput.addEventListener("input", () => {
    state.searchQuery = searchInput.value;
    if (searchDebounceTimer !== null) {
      window.clearTimeout(searchDebounceTimer);
    }
    searchDebounceTimer = window.setTimeout(() => {
      searchDebounceTimer = null;
      state.displayLimit = LOG_PAGE_SIZE;
      renderListOnly();
    }, SEARCH_DEBOUNCE_MS);
  });

  renderListOnly();
  card.appendChild(viewer);
  root.appendChild(card);
  container.appendChild(root);
}
