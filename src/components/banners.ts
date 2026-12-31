import { el, type OperationResult } from "../api";
import { backendText } from "../backendText";
import { t } from "../i18n";

export function renderSafetyBanner(): HTMLElement {
  return el("div", { className: "banner banner-warn" }, [
    el("div", { className: "banner-title", text: t("safetyTitle") }),
    el("div", { text: t("safetyBody") }),
  ]);
}

export function renderOperationBanner(
  res: OperationResult | null,
  err: string | null
): HTMLElement | null {
  if (err) {
    return el("div", { className: "banner banner-danger", text: backendText(err) });
  }
  if (!res) return null;
  const cls = res.success ? "banner banner-success" : "banner banner-danger";
  const box = el("div", { className: cls }, [
    el("div", { className: "banner-title", text: backendText(res.message) }),
  ]);
  if (res.details.length > 0) {
    box.appendChild(
      el("div", { className: "notes-box", text: res.details.map(backendText).join("\n") })
    );
  }
  return box;
}
