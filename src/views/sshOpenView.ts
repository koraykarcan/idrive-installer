import {
  clearEl,
  el,
  formatError,
  launchBavarianSsh,
  launchXayanixEvoSsh,
  writeNbtSshUsb,
  type OperationResult,
} from "../api";
import { renderOperationBanner, renderSafetyBanner } from "../components/banners";
import { renderFilePickerRow } from "../components/filePicker";
import { renderPermanentSshBox } from "../components/permanentSshBox";
import {
  appendUsbPicker,
  createUsbPickerState,
  loadUsbDrivesForState,
  type UsbPickerState,
} from "../components/usbPicker";
import { t } from "../i18n";
import { guideLink } from "./guideView";
import type { UnitViewState } from "./unitView";

export interface SshOpenViewState extends UsbPickerState {
  nbtBinPath: string | null;
  usbWriting: boolean;
  nbtResult: OperationResult | null;
  nbtError: string | null;

  permanentRunning: boolean;
  permanentResult: OperationResult | null;
  permanentError: string | null;

  bavarianRunning: boolean;
  bavarianResult: OperationResult | null;
  bavarianError: string | null;

  xayanixGatewayIp: string;
  xayanixRunning: boolean;
  xayanixResult: OperationResult | null;
  xayanixError: string | null;
}

export function createSshOpenViewState(): SshOpenViewState {
  return {
    ...createUsbPickerState(),
    nbtBinPath: null,
    usbWriting: false,
    nbtResult: null,
    nbtError: null,

    permanentRunning: false,
    permanentResult: null,
    permanentError: null,

    bavarianRunning: false,
    bavarianResult: null,
    bavarianError: null,

    xayanixGatewayIp: "",
    xayanixRunning: false,
    xayanixResult: null,
    xayanixError: null,
  };
}

export function renderSshOpenView(
  container: HTMLElement,
  state: SshOpenViewState,
  /** The NBT page, whose connection is used here too. */
  nbt: UnitViewState,
  onOpenGuide: () => void,
  rerender: () => void
): void {
  clearEl(container);

  if (!state.usbLoadedOnce && !state.usbLoading) {
    state.usbLoadedOnce = true;
    void loadUsbDrivesForState(state, {
      onError: (msg) => {
        state.nbtError = msg;
      },
      rerender,
    });
  }

  const root = el("div", { className: "view-container" });

  root.appendChild(
    el("div", { className: "view-header" }, [
      el("div", { className: "view-title-group" }, [
        el("h1", { text: t("sshOpenTitle") }),
        el("p", { text: t("sshOpenDesc") }),
        guideLink(onOpenGuide),
      ]),
    ])
  );

  root.appendChild(renderSafetyBanner());

  // Card 1: NBT (iDrive 4)
  const nbtCard = el("section", { className: "card" });
  nbtCard.appendChild(
    el("div", { className: "card-header" }, [
      el("div", {}, [
        el("h2", { className: "card-title", text: t("sshNbtCardTitle") }),
        el("p", { className: "card-subtitle", text: t("sshNbtCardDesc") }),
      ]),
      el("span", { className: "badge badge-beta", text: t("badgeBeta") }),
    ])
  );

  nbtCard.appendChild(
    el("div", { className: "banner banner-info", text: t("sshNbtValinetNote") })
  );

  // File picker for NBT_SSH.BIN
  nbtCard.appendChild(
    renderFilePickerRow({
      label: t("nbtBinLabel"),
      value: state.nbtBinPath,
      extensions: ["bin", "BIN"],
      filterName: "NBT SSH BIN",
      onChange: (picked) => {
        state.nbtBinPath = picked;
        rerender();
      },
    })
  );

  // USB Drive picker
  const selectedDrive = appendUsbPicker(nbtCard, state, {
    onResult: (res) => {
      state.nbtResult = res;
    },
    onError: (msg) => {
      state.nbtError = msg;
    },
    onClearError: () => {
      state.nbtError = null;
    },
    rerender,
  });

  const writeBtn = el("button", {
    className: "btn btn-primary",
    text: state.usbWriting ? t("writingUsb") : t("writeNbtSshBtn"),
    attrs: { type: "button" },
  });
  writeBtn.disabled =
    state.usbWriting ||
    !state.nbtBinPath ||
    !selectedDrive ||
    !selectedDrive.is_fat32;
  writeBtn.addEventListener("click", async () => {
    if (!state.nbtBinPath || !selectedDrive) return;
    state.usbWriting = true;
    state.nbtError = null;
    state.nbtResult = null;
    rerender();
    try {
      state.nbtResult = await writeNbtSshUsb(
        state.nbtBinPath,
        selectedDrive.mount_point
      );
    } catch (err) {
      state.nbtError = formatError(err);
    } finally {
      state.usbWriting = false;
      rerender();
    }
  });
  nbtCard.appendChild(el("div", { className: "btn-row" }, [writeBtn]));

  const nbtBanner = renderOperationBanner(state.nbtResult, state.nbtError);
  if (nbtBanner) nbtCard.appendChild(nbtBanner);
  nbtCard.appendChild(renderPermanentSshBox(state, nbt, rerender));
  root.appendChild(nbtCard);

  // Card 2: NBT EVO (iDrive 5/6)
  const evoCard = el("section", { className: "card" });
  evoCard.appendChild(
    el("div", { className: "card-header" }, [
      el("h2", { className: "card-title", text: t("sshEvoCardTitle") }),
      el("span", { className: "badge badge-beta", text: t("badgeBeta") }),
    ])
  );

  // Option A: Bavarian SSH Client
  const optA = el(
    "div",
    {
      className: "list-row",
      attrs: { style: "flex-direction: column; align-items: stretch;" },
    },
    [
      el("div", { className: "list-row-title", text: t("sshEvoOptATitle") }),
      el("div", { className: "field-hint", text: t("sshEvoOptADesc") }),
    ]
  );
  const bavBtn = el("button", {
    className: "btn btn-primary",
    text: state.bavarianRunning ? t("launching") : t("launchBavarianBtn"),
    attrs: { type: "button", style: "align-self: flex-start; margin-top: 6px;" },
  });
  bavBtn.disabled = state.bavarianRunning;
  bavBtn.addEventListener("click", async () => {
    state.bavarianRunning = true;
    state.bavarianError = null;
    state.bavarianResult = null;
    rerender();
    try {
      state.bavarianResult = await launchBavarianSsh();
    } catch (err) {
      state.bavarianError = formatError(err);
    } finally {
      state.bavarianRunning = false;
      rerender();
    }
  });
  optA.appendChild(bavBtn);
  const bavBanner = renderOperationBanner(
    state.bavarianResult,
    state.bavarianError
  );
  if (bavBanner) optA.appendChild(bavBanner);
  evoCard.appendChild(optA);

  // Option B: Xayanix EVO SSH Unlocker
  const optB = el(
    "div",
    {
      className: "list-row",
      attrs: { style: "flex-direction: column; align-items: stretch;" },
    },
    [
      el("div", { className: "list-row-title", text: t("sshEvoOptBTitle") }),
      el("div", { className: "field-hint", text: t("sshEvoOptBDesc") }),
      el("div", { className: "banner banner-warn" }, [
        el("div", { className: "banner-title", text: t("sshEvoOptBBlackTitle") }),
        el("div", { text: t("sshEvoOptBBlackBody") }),
      ]),
    ]
  );

  const gwInput = el("input", {
    className: "input input-mono",
    attrs: {
      type: "text",
      placeholder: t("gatewayIpPlaceholder"),
      value: state.xayanixGatewayIp,
    },
  });
  gwInput.addEventListener("input", () => {
    state.xayanixGatewayIp = gwInput.value;
  });

  optB.appendChild(
    el("div", { className: "field", attrs: { style: "margin-top: 6px;" } }, [
      el("label", { text: t("gatewayIpLabel") }),
      gwInput,
    ])
  );

  const xayBtn = el("button", {
    className: "btn btn-primary",
    text: state.xayanixRunning ? t("launching") : t("launchXayanixBtn"),
    attrs: { type: "button", style: "align-self: flex-start; margin-top: 8px;" },
  });
  xayBtn.disabled = state.xayanixRunning;
  xayBtn.addEventListener("click", async () => {
    state.xayanixRunning = true;
    state.xayanixError = null;
    state.xayanixResult = null;
    rerender();
    try {
      const gw = state.xayanixGatewayIp.trim();
      state.xayanixResult = await launchXayanixEvoSsh(gw ? gw : null);
    } catch (err) {
      state.xayanixError = formatError(err);
    } finally {
      state.xayanixRunning = false;
      rerender();
    }
  });
  optB.appendChild(xayBtn);
  const xayBanner = renderOperationBanner(
    state.xayanixResult,
    state.xayanixError
  );
  if (xayBanner) optB.appendChild(xayBanner);
  evoCard.appendChild(optB);

  root.appendChild(evoCard);
  container.appendChild(root);
}
