import { el, formatError, switchNbtOnline, type SshConnectionParams } from "../api";
import { t } from "../i18n";
import type { UnitViewState } from "../views/unitView";
import { renderOperationBanner } from "./banners";

/**
 * For an NBT whose BMW online services are blocked by the SSH unlock file: switches the start entry of that file
 * off, or on again. Shown only when the check has found something to switch.
 */
export function renderOnlineBox(
  state: UnitViewState,
  opts: {
    params: () => SshConnectionParams;
    onError: (msg: string) => void;
    rerender: () => void;
  }
): HTMLElement | null {
  const step = state.onlineStep;
  const banner = renderOperationBanner(state.onlineResult, state.onlineError);
  if (!step) return banner;
  const fix = step === "fix";

  const box = el("div", {
    className: "list-row",
    attrs: { style: "flex-direction: column; align-items: stretch;" },
  });
  if (banner) box.appendChild(banner);
  box.appendChild(el("div", { className: "list-row-title", text: t(fix ? "onlineFixTitle" : "onlineUndoTitle") }));
  box.appendChild(el("div", { className: "field-hint", text: t(fix ? "onlineFixHint" : "onlineUndoHint") }));

  const confirm = el("input", { attrs: { type: "checkbox" } });
  confirm.checked = state.onlineConfirmed;
  confirm.disabled = state.busyAction !== null;
  confirm.addEventListener("change", () => {
    state.onlineConfirmed = confirm.checked;
    opts.rerender();
  });
  box.appendChild(
    el("label", { className: "checkbox-label" }, [confirm, t(fix ? "onlineFixConfirm" : "onlineUndoConfirm")])
  );

  const button = el("button", {
    className: "btn btn-primary",
    text: t(state.busyAction === "online" ? "onlineRunning" : fix ? "onlineFixBtn" : "onlineUndoBtn"),
    attrs: { type: "button" },
  });
  button.disabled = state.busyAction !== null || !state.onlineConfirmed;
  button.addEventListener("click", async () => {
    state.busyAction = "online";
    state.onlineResult = null;
    state.onlineError = null;
    opts.rerender();
    try {
      state.onlineResult = await switchNbtOnline(opts.params(), step);
      // What the check has found is no longer true. The other direction is, if something was changed.
      state.checkReport = null;
      state.onlineStep = !state.onlineResult.requires_reboot ? null : fix ? "undo" : "fix";
    } catch (err) {
      state.onlineError = formatError(err);
      opts.onError(state.onlineError);
    } finally {
      state.onlineConfirmed = false;
      state.busyAction = null;
      opts.rerender();
    }
  });
  box.appendChild(el("div", { className: "btn-row" }, [button]));
  return box;
}
