import {
  checkNbt,
  el,
  formatError,
  pickSaveZipPath,
  saveUnitLogs,
  type CheckItem,
  type CheckState,
  type NbtCheckReport,
  type SavedUnitLogs,
  type SshConnectionParams,
} from "../api";
import { backendText } from "../backendText";
import { t } from "../i18n";
import type { UnitViewState } from "../views/unitView";
import { renderOnlineBox } from "./onlineBox";

/** A state has a word and not only a colour. "Could not check" must never look like "fine". */
function stateBadge(state: CheckState): HTMLElement {
  switch (state) {
    case "ok":
      return el("span", { className: "badge badge-success", text: t("checkStateOk") });
    case "problem":
      return el("span", { className: "badge badge-danger", text: t("checkStateProblem") });
    case "unknown":
      return el("span", { className: "badge badge-warn", text: t("checkStateUnknown") });
    case "note":
      return el("span", { className: "badge badge-neutral", text: t("checkStateNote") });
  }
}

const SUMMARY_BANNER: Record<CheckState, string> = {
  ok: "banner banner-success",
  problem: "banner banner-danger",
  unknown: "banner banner-warn",
  note: "banner banner-info",
};

/** What needs the user comes first. */
const ORDER: CheckState[] = ["problem", "unknown", "note", "ok"];

function checkRow(item: CheckItem): HTMLElement {
  const main = el("div", { className: "list-row-main" }, [
    el("div", { className: "list-row-title", text: backendText(item.text) }),
  ]);
  if (item.action) {
    main.appendChild(el("div", { className: "list-row-meta", text: backendText(item.action) }));
  }
  return el("div", { className: "list-row" }, [main, stateBadge(item.state)]);
}

function renderReport(report: NbtCheckReport): HTMLElement {
  const items = ORDER.flatMap((state) => report.items.filter((item) => item.state === state));
  return el("div", { className: "field" }, [
    el("div", { className: SUMMARY_BANNER[report.state], text: backendText(report.summary) }),
    el("div", { className: "item-list" }, items.map(checkRow)),
  ]);
}

function renderSavedLogs(saved: SavedUnitLogs): HTMLElement {
  const box = el("div", { className: saved.complete ? "banner banner-success" : "banner banner-warn" }, [
    el("div", { className: "banner-title", text: backendText(saved.message) }),
    el("div", { text: t("unitLogsLook") }),
  ]);
  if (saved.missing.length > 0) {
    const lines = saved.missing.map((m) => `${backendText(m.name)}: ${backendText(m.reason)}`);
    box.appendChild(el("div", { className: "notes-box", text: [t("unitLogsMissing"), ...lines].join("\n") }));
  }
  return box;
}

/** What to know about the logs of the packages for this head unit. */
function logsHint(unit: UnitViewState["unit"]): string | null {
  switch (unit) {
    case "nbt":
      return null;
    case "nbtevo":
      return t("unitLogsHintEvo");
    case "nbtevo_id4":
      return t("unitLogsHintId4");
    case "entrynav2":
      return t("unitLogsHintEntrynav2");
  }
}

/**
 * Finds out what is wrong with an installed package: the check of an NBT, and the logs of any head unit
 * with SSH. Both change nothing on the head unit.
 */
export function renderCheckCard(
  state: UnitViewState,
  opts: {
    params: () => SshConnectionParams;
    onHostKey: (fingerprint: string) => void;
    onError: (msg: string) => void;
    rerender: () => void;
  }
): HTMLElement {
  const hasCheck = state.unit === "nbt";
  const card = el("section", { className: "card" }, [
    el("div", { className: "card-header" }, [
      el("h2", { className: "card-title", text: t(hasCheck ? "checkTitle" : "unitLogsTitle") }),
    ]),
  ]);
  if (hasCheck) card.appendChild(el("div", { className: "field-hint", text: t("checkHint") }));
  card.appendChild(el("div", { className: "field-hint", text: t("unitLogsHint") }));
  const hint = logsHint(state.unit);
  if (hint) card.appendChild(el("div", { className: "field-hint", text: hint }));

  /** Runs one of the two. Only one thing runs on a page at a time. */
  const run = async (action: "check" | "logs", work: () => Promise<{ host_key_fingerprint: string }>): Promise<void> => {
    state.busyAction = action;
    state.checkReport = null;
    state.savedLogs = null;
    state.checkError = null;
    state.onlineStep = null;
    state.onlineConfirmed = false;
    state.onlineResult = null;
    state.onlineError = null;
    opts.rerender();
    try {
      opts.onHostKey((await work()).host_key_fingerprint);
    } catch (err) {
      state.checkError = formatError(err);
      opts.onError(state.checkError);
    } finally {
      state.busyAction = null;
      opts.rerender();
    }
  };

  const buttons: HTMLElement[] = [];
  if (hasCheck) {
    const checkBtn = el("button", {
      className: "btn btn-primary",
      text: state.busyAction === "check" ? t("checking") : t("checkBtn"),
      attrs: { type: "button" },
    });
    checkBtn.disabled = state.busyAction !== null;
    checkBtn.addEventListener("click", () =>
      run("check", async () => {
        const report = await checkNbt(opts.params());
        state.checkReport = report;
        state.onlineStep = report.online_step;
        return report;
      })
    );
    buttons.push(checkBtn);
  }

  const logsBtn = el("button", {
    className: "btn",
    text: state.busyAction === "logs" ? t("unitLogsSaving") : t("unitLogsBtn"),
    attrs: { type: "button" },
  });
  logsBtn.disabled = state.busyAction !== null;
  logsBtn.addEventListener("click", async () => {
    let path: string | null;
    try {
      const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
      path = await pickSaveZipPath(`idrive-${state.unit}-logs-${stamp}.zip`);
    } catch (err) {
      state.checkError = formatError(err);
      opts.rerender();
      return;
    }
    // Something else may have started while the window was open.
    if (!path || state.busyAction !== null) return;
    const target = path;
    await run("logs", async () => (state.savedLogs = await saveUnitLogs(opts.params(), state.unit, target)));
  });
  buttons.push(logsBtn);
  card.appendChild(el("div", { className: "btn-row" }, buttons));

  if (state.checkError) {
    card.appendChild(
      el("div", { className: "banner banner-danger", text: backendText(state.checkError) })
    );
  }
  if (state.savedLogs) card.appendChild(renderSavedLogs(state.savedLogs));
  if (state.checkReport) card.appendChild(renderReport(state.checkReport));
  const online = renderOnlineBox(state, opts);
  if (online) card.appendChild(online);
  return card;
}
