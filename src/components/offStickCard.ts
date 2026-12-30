import { el, formatError, writeNbtOffStick } from "../api";
import { t } from "../i18n";
import type { UnitViewState } from "../views/unitView";
import { renderOperationBanner } from "./banners";
import { appendUsbPicker, loadUsbDrivesForState } from "./usbPicker";

/** For an NBT that keeps restarting: a USB stick that keeps CarPlay / Android Auto off while it is in the car. */
export function renderOffStickCard(state: UnitViewState, rerender: () => void): HTMLElement {
  const card = el("section", { className: "card" }, [
    el("div", { className: "card-header" }, [el("h2", { className: "card-title", text: t("offStickTitle") })]),
    el("div", { className: "field-hint", text: t("offStickHint") }),
  ]);
  const onError = (msg: string): void => {
    state.offStickError = msg;
  };

  if (!state.offStickOpen) {
    const openBtn = el("button", { className: "btn", text: t("offStickOpenBtn"), attrs: { type: "button" } });
    openBtn.addEventListener("click", () => {
      state.offStickOpen = true;
      if (state.usbLoadedOnce || state.usbLoading) rerender();
      else void loadUsbDrivesForState(state, { onError, rerender });
    });
    card.appendChild(el("div", { className: "btn-row" }, [openBtn]));
    return card;
  }

  const drive = appendUsbPicker(card, state, {
    onResult: (res) => {
      state.offStickResult = res;
    },
    onError,
    onClearError: () => {
      state.offStickError = null;
    },
    rerender,
  });
  const writeBtn = el("button", {
    className: "btn btn-primary",
    text: state.busyAction === "off_stick" ? t("writingUsb") : t("offStickBtn"),
    attrs: { type: "button" },
  });
  writeBtn.disabled = state.busyAction !== null || !drive || !drive.is_fat32;
  writeBtn.addEventListener("click", async () => {
    if (!drive) return;
    state.busyAction = "off_stick";
    state.offStickError = null;
    state.offStickResult = null;
    rerender();
    try {
      state.offStickResult = await writeNbtOffStick(drive.mount_point);
    } catch (err) {
      onError(formatError(err));
    } finally {
      state.busyAction = null;
      rerender();
    }
  });
  card.appendChild(el("div", { className: "field-hint", text: t("offStickWrites") }));
  card.appendChild(el("div", { className: "btn-row" }, [writeBtn]));
  const banner = renderOperationBanner(state.offStickResult, state.offStickError);
  if (banner) card.appendChild(banner);
  return card;
}
