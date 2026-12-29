import {
  checkNbt,
  el,
  formatError,
  type CheckItem,
  type CheckState,
  type NbtCheckReport,
  type SshConnectionParams,
} from "../api";
import { backendText } from "../backendText";
import { t } from "../i18n";
import type { UnitViewState } from "../views/unitView";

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

/** Reads the state of an installed package. Changes nothing on the head unit. */
export function renderCheckCard(
  state: UnitViewState,
  opts: {
    params: () => SshConnectionParams;
    onHostKey: (fingerprint: string) => void;
    onError: (msg: string) => void;
    rerender: () => void;
  }
): HTMLElement {
  const card = el("section", { className: "card" }, [
    el("div", { className: "card-header" }, [
      el("h2", { className: "card-title", text: t("checkTitle") }),
    ]),
    el("div", { className: "field-hint", text: t("checkHint") }),
  ]);

  const checkBtn = el("button", {
    className: "btn btn-primary",
    text: state.busyAction === "check" ? t("checking") : t("checkBtn"),
    attrs: { type: "button" },
  });
  checkBtn.disabled = state.busyAction !== null;
  checkBtn.addEventListener("click", async () => {
    state.busyAction = "check";
    state.checkReport = null;
    state.checkError = null;
    opts.rerender();
    try {
      const report = await checkNbt(opts.params());
      state.checkReport = report;
      opts.onHostKey(report.host_key_fingerprint);
    } catch (err) {
      state.checkError = formatError(err);
      opts.onError(state.checkError);
    } finally {
      state.busyAction = null;
      opts.rerender();
    }
  });
  card.appendChild(el("div", { className: "btn-row" }, [checkBtn]));

  if (state.checkError) {
    card.appendChild(
      el("div", { className: "banner banner-danger", text: backendText(state.checkError) })
    );
  }
  if (state.checkReport) card.appendChild(renderReport(state.checkReport));
  return card;
}
