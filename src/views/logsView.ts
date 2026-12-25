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
import { t } from "../i18n";

export interface LogsViewState {
  levelFilter: "all" | LogLevel;
  searchQuery: string;
  statusMessage: string | null;
  statusError: string | null;
}

export function createLogsViewState(): LogsViewState {
  return {
    levelFilter: "all",
    searchQuery: "",
    statusMessage: null,
    statusError: null,
  };
}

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

export function renderLogsView(
  container: HTMLElement,
  logs: LogEntry[],
  state: LogsViewState,
  onLogsCleared: () => void,
  rerender: () => void
): void {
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
          try {
            const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
            const path = await pickSaveLogPath(`idrive-installer-${stamp}.log`);
            if (!path) return;
            const saved = await saveLogsToFile(path);
            state.statusMessage = `${t("logsSavedMsg")} ${saved}`;
          } catch (err) {
            state.statusError = formatError(err);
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
      el("div", { className: "banner banner-danger", text: state.statusError })
    );
  }

  // Filter Card
  const card = el("section", { className: "card" });

  const filterRow = el("div", { className: "input-row" });

  const levelSelect = el("select", {
    className: "select",
    attrs: { "aria-label": "Log level filter", style: "max-width: 180px;" },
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
  levelSelect.addEventListener("change", () => {
    state.levelFilter = levelSelect.value as "all" | LogLevel;
    rerender();
  });

  const searchInput = el("input", {
    className: "input",
    attrs: {
      type: "search",
      placeholder: t("logsSearchPlaceholder"),
      value: state.searchQuery,
    },
  });
  searchInput.addEventListener("input", () => {
    state.searchQuery = searchInput.value;
    renderListOnly();
  });

  filterRow.appendChild(levelSelect);
  filterRow.appendChild(searchInput);
  card.appendChild(filterRow);

  const viewer = el("div", {
    className: "log-viewer",
    attrs: { role: "log", "aria-live": "polite" },
  });

  const renderListOnly = (): void => {
    clearEl(viewer);
    const q = state.searchQuery.trim().toLowerCase();
    const filtered = logs.filter((entry) => {
      if (state.levelFilter !== "all" && entry.level !== state.levelFilter) {
        return false;
      }
      if (!q) return true;
      return (
        entry.message.toLowerCase().includes(q) ||
        entry.source.toLowerCase().includes(q) ||
        entry.timestamp.toLowerCase().includes(q)
      );
    });

    if (filtered.length === 0) {
      viewer.appendChild(
        el("div", {
          className: "field-hint",
          text: t("logsEmpty"),
          attrs: { style: "padding: 16px;" },
        })
      );
      return;
    }

    for (let i = filtered.length - 1; i >= 0; i--) {
      const entry = filtered[i];
      const line = el("div", { className: "log-line" }, [
        el("span", { className: "log-ts", text: entry.timestamp }),
        el("span", {
          className: badgeClassForLevel(entry.level),
          text: entry.level.toUpperCase(),
        }),
        el("span", { className: "log-src", text: entry.source }),
        el("span", { className: "log-msg", text: entry.message }),
      ]);
      viewer.appendChild(line);
    }
  };

  renderListOnly();
  card.appendChild(viewer);
  root.appendChild(card);
  container.appendChild(root);
}
