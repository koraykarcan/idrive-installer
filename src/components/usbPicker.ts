import {
  ejectUsbDrive,
  el,
  formatBytes,
  formatError,
  listUsbDrives,
  type OperationResult,
  type UsbDrive,
} from "../api";
import { t } from "../i18n";

export interface UsbPickerState {
  usbDrives: UsbDrive[];
  usbLoading: boolean;
  usbLoadedOnce: boolean;
  selectedUsbMount: string | null;
  usbEjecting: boolean;
}

export function createUsbPickerState(): UsbPickerState {
  return {
    usbDrives: [],
    usbLoading: false,
    usbLoadedOnce: false,
    selectedUsbMount: null,
    usbEjecting: false,
  };
}

export function getSelectedUsbDrive(state: UsbPickerState): UsbDrive | undefined {
  return state.usbDrives.find((d) => d.mount_point === state.selectedUsbMount);
}

export async function loadUsbDrivesForState(
  state: UsbPickerState,
  opts: {
    forceRefresh?: boolean;
    onError: (msg: string) => void;
    rerender: () => void;
  }
): Promise<void> {
  state.usbLoading = true;
  opts.rerender();
  try {
    state.usbDrives = await listUsbDrives(Boolean(opts.forceRefresh));
    state.usbLoadedOnce = true;
    if (
      state.selectedUsbMount &&
      !state.usbDrives.some((d) => d.mount_point === state.selectedUsbMount)
    ) {
      state.selectedUsbMount = null;
    }
    if (!state.selectedUsbMount) {
      const fat = state.usbDrives.find((d) => d.is_fat32);
      if (fat) state.selectedUsbMount = fat.mount_point;
    }
  } catch (err) {
    opts.onError(formatError(err));
  } finally {
    state.usbLoading = false;
    opts.rerender();
  }
}

export interface UsbPickerRenderOptions {
  title?: string;
  asCardTitle?: boolean;
  onResult: (res: OperationResult) => void;
  onError: (msg: string) => void;
  onClearError?: () => void;
  rerender: () => void;
}

export function appendUsbPicker(
  parent: HTMLElement,
  state: UsbPickerState,
  opts: UsbPickerRenderOptions
): UsbDrive | undefined {
  const refreshBtn = el("button", {
    className: "btn btn-sm",
    text: state.usbLoading ? t("usbScanning") : t("usbRefreshBtn"),
    attrs: { type: "button" },
  });
  refreshBtn.disabled = state.usbLoading;
  refreshBtn.addEventListener("click", () => {
    opts.onClearError?.();
    void loadUsbDrivesForState(state, {
      forceRefresh: true,
      onError: opts.onError,
      rerender: opts.rerender,
    });
  });

  const titleNode = opts.asCardTitle
    ? el("h2", { className: "card-title", text: opts.title ?? t("usbTitle") })
    : el("span", { className: "kv-label", text: opts.title ?? t("usbTitle") });

  parent.appendChild(
    el("div", { className: "card-header" }, [titleNode, refreshBtn])
  );

  if (state.usbDrives.length === 0) {
    parent.appendChild(el("div", { className: "field-hint", text: t("usbEmpty") }));
  } else {
    const list = el("div", { className: "item-list" });
    for (const d of state.usbDrives) {
      const selected = state.selectedUsbMount === d.mount_point;
      const row = el("div", {
        className: `list-row${selected ? " selected" : ""}`,
      });
      row.appendChild(
        el("div", { className: "list-row-main" }, [
          el("div", { className: "list-row-title" }, [
            el("span", { text: d.label || d.mount_point }),
            el("span", {
              className: d.is_fat32
                ? "badge badge-success"
                : "badge badge-danger",
              text: d.is_fat32
                ? t("badgeFat32")
                : `${t("badgeNotFat32")} (${d.filesystem})`,
            }),
          ]),
          el("div", {
            className: "list-row-meta mono",
            text: `${d.mount_point} • ${formatBytes(d.size_bytes)}`,
          }),
        ])
      );

      const actions = el("div", { className: "btn-row" });
      const selBtn = el("button", {
        className: selected ? "btn btn-sm btn-primary" : "btn btn-sm",
        text: t("useCandidate"),
        attrs: { type: "button" },
      });
      selBtn.addEventListener("click", () => {
        state.selectedUsbMount = d.mount_point;
        opts.rerender();
      });

      const ejectBtn = el("button", {
        className: "btn btn-sm",
        text: state.usbEjecting ? t("usbEjecting") : t("usbEjectBtn"),
        attrs: { type: "button" },
      });
      ejectBtn.disabled = state.usbEjecting;
      ejectBtn.addEventListener("click", async () => {
        state.usbEjecting = true;
        opts.onClearError?.();
        opts.rerender();
        try {
          const msg = await ejectUsbDrive(d.mount_point || d.id);
          opts.onResult({
            success: true,
            message: msg,
            verified: true,
            requires_reboot: false,
            host_key_fingerprint: null,
            details: [],
          });
          await loadUsbDrivesForState(state, {
            forceRefresh: true,
            onError: opts.onError,
            rerender: opts.rerender,
          });
        } catch (err) {
          opts.onError(formatError(err));
        } finally {
          state.usbEjecting = false;
          opts.rerender();
        }
      });

      actions.appendChild(selBtn);
      actions.appendChild(ejectBtn);
      row.appendChild(actions);
      list.appendChild(row);
    }
    parent.appendChild(list);
  }

  const selectedDrive = getSelectedUsbDrive(state);
  if (selectedDrive && !selectedDrive.is_fat32) {
    parent.appendChild(
      el("div", { className: "banner banner-danger", text: t("usbFat32Warn") })
    );
  }

  return selectedDrive;
}
