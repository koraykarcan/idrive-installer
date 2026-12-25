import {
  clearEl,
  ejectUsbDrive,
  el,
  formatBytes,
  formatError,
  launchBavarianSsh,
  launchXayanixEvoSsh,
  listUsbDrives,
  pickFile,
  writeNbtSshUsb,
  type OperationResult,
  type UsbDrive,
} from "../api";
import { t } from "../i18n";

export interface SshOpenViewState {
  nbtBinPath: string | null;
  usbDrives: UsbDrive[];
  usbLoading: boolean;
  usbLoadedOnce: boolean;
  selectedUsbMount: string | null;
  usbWriting: boolean;
  usbEjecting: boolean;
  nbtResult: OperationResult | null;
  nbtError: string | null;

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
    nbtBinPath: null,
    usbDrives: [],
    usbLoading: false,
    usbLoadedOnce: false,
    selectedUsbMount: null,
    usbWriting: false,
    usbEjecting: false,
    nbtResult: null,
    nbtError: null,

    bavarianRunning: false,
    bavarianResult: null,
    bavarianError: null,

    xayanixGatewayIp: "",
    xayanixRunning: false,
    xayanixResult: null,
    xayanixError: null,
  };
}

function renderOperationBanner(
  res: OperationResult | null,
  err: string | null
): HTMLElement | null {
  if (err) {
    return el("div", { className: "banner banner-danger", text: err });
  }
  if (!res) return null;
  const cls = res.success ? "banner banner-success" : "banner banner-danger";
  const box = el("div", { className: cls }, [
    el("div", { className: "banner-title", text: res.message }),
  ]);
  if (res.details.length > 0) {
    box.appendChild(
      el("div", { className: "notes-box", text: res.details.join("\n") })
    );
  }
  return box;
}

export function renderSshOpenView(
  container: HTMLElement,
  state: SshOpenViewState,
  rerender: () => void
): void {
  clearEl(container);

  const loadDrives = async (): Promise<void> => {
    state.usbLoading = true;
    state.nbtError = null;
    rerender();
    try {
      state.usbDrives = await listUsbDrives();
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
      state.nbtError = formatError(err);
    } finally {
      state.usbLoading = false;
      rerender();
    }
  };

  if (!state.usbLoadedOnce && !state.usbLoading) {
    state.usbLoadedOnce = true;
    void loadDrives();
  }

  const root = el("div", { className: "view-container" });

  root.appendChild(
    el("div", { className: "view-header" }, [
      el("div", { className: "view-title-group" }, [
        el("h1", { text: t("sshOpenTitle") }),
        el("p", { text: t("sshOpenDesc") }),
      ]),
    ])
  );

  // Safety Banner
  root.appendChild(
    el("div", { className: "banner banner-warn" }, [
      el("div", { className: "banner-title", text: t("safetyTitle") }),
      el("div", { text: t("safetyBody") }),
    ])
  );

  // Card 1: NBT (iDrive 4)
  const nbtCard = el("section", { className: "card" });
  nbtCard.appendChild(
    el("div", { className: "card-header" }, [
      el("div", {}, [
        el("h2", { className: "card-title", text: t("sshNbtCardTitle") }),
        el("p", { className: "card-subtitle", text: t("sshNbtCardDesc") }),
      ]),
      el("span", { className: "badge badge-warn", text: t("badgeUntested") }),
    ])
  );

  nbtCard.appendChild(
    el("div", { className: "banner banner-info", text: t("sshNbtValinetNote") })
  );

  // File picker for NBT_SSH.BIN
  const binRow = el("div", { className: "field" }, [
    el("label", { text: t("nbtBinLabel") }),
    el("div", { className: "input-row" }, [
      el("input", {
        className: "input input-mono",
        attrs: {
          type: "text",
          readonly: "true",
          value: state.nbtBinPath ?? "",
          placeholder: t("notSelected"),
        },
      }),
      (() => {
        const browseBtn = el("button", {
          className: "btn",
          text: t("browseBtn"),
          attrs: { type: "button" },
        });
        browseBtn.addEventListener("click", async () => {
          const picked = await pickFile(t("nbtBinLabel"), [
            { name: "NBT SSH BIN", extensions: ["bin", "BIN"] },
          ]);
          if (picked) {
            state.nbtBinPath = picked;
            rerender();
          }
        });
        return browseBtn;
      })(),
    ]),
  ]);
  nbtCard.appendChild(binRow);

  // USB Drive picker
  const usbHeader = el("div", { className: "card-header" }, [
    el("span", { className: "kv-label", text: t("usbTitle") }),
    (() => {
      const refBtn = el("button", {
        className: "btn btn-sm",
        text: state.usbLoading ? t("usbScanning") : t("usbRefreshBtn"),
        attrs: { type: "button" },
      });
      refBtn.disabled = state.usbLoading;
      refBtn.addEventListener("click", () => void loadDrives());
      return refBtn;
    })(),
  ]);
  nbtCard.appendChild(usbHeader);

  if (state.usbDrives.length === 0) {
    nbtCard.appendChild(el("div", { className: "field-hint", text: t("usbEmpty") }));
  } else {
    const list = el("div", { className: "item-list" });
    for (const d of state.usbDrives) {
      const selected = state.selectedUsbMount === d.mount_point;
      const row = el("div", {
        className: `list-row${selected ? " selected" : ""}`,
      });
      const main = el("div", { className: "list-row-main" }, [
        el("div", { className: "list-row-title" }, [
          el("span", { text: d.label || d.mount_point }),
          el("span", {
            className: d.is_fat32 ? "badge badge-success" : "badge badge-danger",
            text: d.is_fat32 ? t("badgeFat32") : `${t("badgeNotFat32")} (${d.filesystem})`,
          }),
        ]),
        el("div", {
          className: "list-row-meta mono",
          text: `${d.mount_point} • ${formatBytes(d.size_bytes)}`,
        }),
      ]);

      const actions = el("div", { className: "btn-row" });
      const selBtn = el("button", {
        className: selected ? "btn btn-sm btn-primary" : "btn btn-sm",
        text: t("useCandidate"),
        attrs: { type: "button" },
      });
      selBtn.addEventListener("click", () => {
        state.selectedUsbMount = d.mount_point;
        rerender();
      });

      const ejectBtn = el("button", {
        className: "btn btn-sm",
        text: state.usbEjecting ? t("usbEjecting") : t("usbEjectBtn"),
        attrs: { type: "button" },
      });
      ejectBtn.disabled = state.usbEjecting;
      ejectBtn.addEventListener("click", async () => {
        state.usbEjecting = true;
        state.nbtError = null;
        rerender();
        try {
          const msg = await ejectUsbDrive(d.mount_point || d.id);
          state.nbtResult = {
            success: true,
            message: msg,
            verified: true,
            requires_reboot: false,
            host_key_fingerprint: null,
            details: [],
          };
          await loadDrives();
        } catch (err) {
          state.nbtError = formatError(err);
        } finally {
          state.usbEjecting = false;
          rerender();
        }
      });

      actions.appendChild(selBtn);
      actions.appendChild(ejectBtn);
      row.appendChild(main);
      row.appendChild(actions);
      list.appendChild(row);
    }
    nbtCard.appendChild(list);
  }

  const selectedDrive = state.usbDrives.find(
    (d) => d.mount_point === state.selectedUsbMount
  );
  if (selectedDrive && !selectedDrive.is_fat32) {
    nbtCard.appendChild(
      el("div", { className: "banner banner-danger", text: t("usbFat32Warn") })
    );
  }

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
  root.appendChild(nbtCard);

  // Card 2: NBT EVO (iDrive 5/6)
  const evoCard = el("section", { className: "card" });
  evoCard.appendChild(
    el("div", { className: "card-header" }, [
      el("h2", { className: "card-title", text: t("sshEvoCardTitle") }),
      el("span", { className: "badge badge-warn", text: t("badgeUntested") }),
    ])
  );

  // Option A: Bavarian SSH Client
  const optA = el("div", { className: "list-row", attrs: { style: "flex-direction: column; align-items: stretch;" } }, [
    el("div", { className: "list-row-title", text: t("sshEvoOptATitle") }),
    el("div", { className: "field-hint", text: t("sshEvoOptADesc") }),
  ]);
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
  const bavBanner = renderOperationBanner(state.bavarianResult, state.bavarianError);
  if (bavBanner) optA.appendChild(bavBanner);
  evoCard.appendChild(optA);

  // Option B: Xayanix EVO SSH Unlocker
  const optB = el("div", { className: "list-row", attrs: { style: "flex-direction: column; align-items: stretch;" } }, [
    el("div", { className: "list-row-title", text: t("sshEvoOptBTitle") }),
    el("div", { className: "field-hint", text: t("sshEvoOptBDesc") }),
  ]);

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
  const xayBanner = renderOperationBanner(state.xayanixResult, state.xayanixError);
  if (xayBanner) optB.appendChild(xayBanner);
  evoCard.appendChild(optB);

  root.appendChild(evoCard);
  container.appendChild(root);
}
