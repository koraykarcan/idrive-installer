import { repoLinks, unitTitle } from "../credits";
import {
  clearEl,
  el,
  formatError,
  prepareCicUsb,
  readCicUsbLogs,
  type CicStickMode,
  type CicStickReport,
  type OperationResult,
  type PackageCatalogItem,
} from "../api";
import { backendText } from "../backendText";
import { renderOperationBanner, renderSafetyBanner } from "../components/banners";
import { renderFilePickerRow } from "../components/filePicker";
import {
  createReleasePickerState,
  loadReleasesForState,
  renderReleasePickerCard,
  type ReleasePickerState,
} from "../components/releasePicker";
import {
  appendUsbPicker,
  createUsbPickerState,
  loadUsbDrivesForState,
  type UsbPickerState,
} from "../components/usbPicker";
import { t } from "../i18n";
import { guideLink, unitWarning } from "./guideView";

export interface CicViewState extends ReleasePickerState, UsbPickerState {
  certPath: string | null;
  keyPath: string | null;

  mode: CicStickMode;
  riskAccepted: boolean;

  preparing: boolean;
  opResult: OperationResult | null;
  opError: string | null;

  readingLogs: boolean;
  cicLogsReport: CicStickReport | null;
  cicLogsError: string | null;
}

export function createCicViewState(): CicViewState {
  return {
    ...createReleasePickerState("cic_aa"),
    ...createUsbPickerState(),

    certPath: null,
    keyPath: null,

    mode: "install",
    riskAccepted: false,

    preparing: false,
    opResult: null,
    opError: null,

    readingLogs: false,
    cicLogsReport: null,
    cicLogsError: null,
  };
}

export function renderCicView(
  container: HTMLElement,
  state: CicViewState,
  catalog: PackageCatalogItem[],
  rerender: () => void,
  onOpenGuide: () => void
): void {
  clearEl(container);

  const cicPackages = catalog.filter((p) => p.unit === "cic");
  if (
    cicPackages.length > 0 &&
    !cicPackages.some((p) => p.id === state.selectedPackageId)
  ) {
    state.selectedPackageId = cicPackages[0].id;
  }

  if (
    state.selectedPackageId &&
    state.releasesLoadedForPkg !== state.selectedPackageId
  ) {
    state.releasesLoadedForPkg = state.selectedPackageId;
    void loadReleasesForState(state, { rerender });
  }

  if (!state.usbLoadedOnce && !state.usbLoading) {
    state.usbLoadedOnce = true;
    void loadUsbDrivesForState(state, {
      onError: (msg) => {
        state.opError = msg;
      },
      rerender,
    });
  }

  const root = el("div", { className: "view-container" });

  // Header
  root.appendChild(
    el("div", { className: "view-header" }, [
      el("div", { className: "view-title-group" }, [
        unitTitle(t("cicTitle"), catalog, "cic"),
        el("p", { text: t("cicDesc") }),
        guideLink(onOpenGuide),
      ]),
      el("span", { className: "badge badge-beta", text: t("badgeBeta") }),
    ])
  );

  root.appendChild(renderSafetyBanner());
  const warning = unitWarning("cic");
  if (warning) root.appendChild(warning);

  // =========================================================================
  // STEP 1: Package & Release Selection
  // =========================================================================
  const { card: step1, selectedRelease } = renderReleasePickerCard(state, {
    title: t("cicStep1Title"),
    packages: cicPackages,
    // A CarPlay key must not end up on an Android Auto stick, or the other way round.
    onPackageSelected: () => {
      state.certPath = null;
      state.keyPath = null;
      // Only CarPlay can be updated without the files.
      if (state.mode === "update") state.mode = "install";
    },
    rerender,
  });
  const links = repoLinks(cicPackages);
  if (links) step1.appendChild(links);

  root.appendChild(step1);

  // =========================================================================
  // STEP 2: Certificate & Key Files
  // =========================================================================
  const isCarPlay = state.selectedPackageId === "cic_carplay";
  const updating = isCarPlay && state.mode === "update";
  const step2 = el("section", { className: "card" });
  step2.appendChild(
    el("div", { className: "card-header" }, [
      el("h2", { className: "card-title", text: t("cicStep2Title") }),
    ])
  );

  step2.appendChild(
    el("div", {
      className: "banner banner-info",
      text: updating ? t("cicUpdateNote") : isCarPlay ? t("cicCertCpNote") : t("cicCertAaNote"),
    })
  );

  if (!updating) {
    step2.appendChild(
      renderFilePickerRow({
        label: t("certPathLabel"),
        value: state.certPath,
        extensions: ["pem", "crt", "cer", "der", "bin", ...(isCarPlay ? ["p7b"] : [])],
        clearable: true,
        onChange: (v) => {
          state.certPath = v;
          rerender();
        },
      })
    );
    step2.appendChild(
      renderFilePickerRow({
        label: t("keyPathLabel"),
        value: state.keyPath,
        extensions: ["pem", "key", "der", "bin", ...(isCarPlay ? ["pk8"] : [])],
        clearable: true,
        onChange: (v) => {
          state.keyPath = v;
          rerender();
        },
      })
    );
  }

  root.appendChild(step2);

  // =========================================================================
  // STEP 3: Prepare USB Stick
  // =========================================================================
  const step3 = el("section", { className: "card" });
  const selectedDrive = appendUsbPicker(step3, state, {
    title: t("cicStep3Title"),
    asCardTitle: true,
    onResult: (res) => {
      state.opResult = res;
    },
    onError: (msg) => {
      state.opError = msg;
    },
    onClearError: () => {
      state.opError = null;
    },
    rerender,
  });

  // What the stick is for
  const modeChoice = (mode: CicStickMode, label: string) => {
    const radio = el("input", { attrs: { type: "radio", name: "cic-mode", value: mode } });
    radio.checked = state.mode === mode;
    radio.addEventListener("change", () => {
      state.mode = mode;
      rerender();
    });
    return el("label", { className: "checkbox-label" }, [radio, label]);
  };

  step3.appendChild(
    el("div", { className: "field" }, [
      el("label", { text: t("cicModeLabel") }),
      el("div", { className: "checkbox-row" }, [
        modeChoice("install", t("cicModeInstall")),
        isCarPlay ? modeChoice("update", t("cicModeUpdate")) : null,
        modeChoice("uninstall", t("cicModeUninstall")),
      ]),
    ])
  );

  // Untested-in-car confirmation
  const riskInput = el("input", { attrs: { type: "checkbox" } });
  riskInput.checked = state.riskAccepted;
  riskInput.addEventListener("change", () => {
    state.riskAccepted = riskInput.checked;
    rerender();
  });
  step3.appendChild(
    el("div", { className: "banner banner-warn" }, [
      el("label", { className: "checkbox-label" }, [
        riskInput,
        t("untestedRiskCheck"),
      ]),
    ])
  );

  const prepareBtn = el("button", {
    className: "btn btn-primary",
    text: state.preparing ? t("preparingUsb") : t("prepareCicUsbBtn"),
    attrs: { type: "button" },
  });
  prepareBtn.disabled =
    state.preparing ||
    !state.riskAccepted ||
    !selectedRelease ||
    !selectedDrive ||
    !selectedDrive.is_fat32;
  prepareBtn.addEventListener("click", async () => {
    if (!selectedRelease || !selectedDrive) return;
    state.preparing = true;
    state.opError = null;
    state.opResult = null;
    rerender();
    try {
      state.opResult = await prepareCicUsb(
        state.selectedPackageId,
        selectedRelease,
        selectedDrive.mount_point,
        updating ? null : state.certPath,
        updating ? null : state.keyPath,
        state.mode
      );
    } catch (err) {
      state.opError = formatError(err);
    } finally {
      state.preparing = false;
      rerender();
    }
  });
  step3.appendChild(el("div", { className: "btn-row" }, [prepareBtn]));

  const opBanner = renderOperationBanner(state.opResult, state.opError);
  if (opBanner) step3.appendChild(opBanner);

  root.appendChild(step3);

  // =========================================================================
  // STEP 4: Read CIC Logs After Returning From Car
  // =========================================================================
  const step4 = el("section", { className: "card" });
  const readLogsBtn = el("button", {
    className: "btn btn-primary btn-sm",
    text: state.readingLogs ? t("readingCicLogs") : t("cicReadLogsBtn"),
    attrs: { type: "button" },
  });
  readLogsBtn.disabled = state.readingLogs || !selectedDrive;
  readLogsBtn.addEventListener("click", async () => {
    if (!selectedDrive) return;
    state.readingLogs = true;
    state.cicLogsError = null;
    state.cicLogsReport = null;
    rerender();
    try {
      state.cicLogsReport = await readCicUsbLogs(selectedDrive.mount_point);
    } catch (err) {
      state.cicLogsError = formatError(err);
    } finally {
      state.readingLogs = false;
      rerender();
    }
  });

  step4.appendChild(
    el("div", { className: "card-header" }, [
      el("div", {}, [
        el("h2", { className: "card-title", text: t("cicStep4Title") }),
        el("p", { className: "card-subtitle", text: t("cicReadLogsDesc") }),
      ]),
      readLogsBtn,
    ])
  );

  if (state.cicLogsError) {
    step4.appendChild(
      el("div", { className: "banner banner-danger", text: backendText(state.cicLogsError) })
    );
  }

  if (state.cicLogsReport) {
    const { status_summary: summary, log_files: logs, has_install_log } = state.cicLogsReport;
    // The backend sends one line for each plugin.
    step4.appendChild(
      el(
        "div",
        { className: `banner ${has_install_log ? "banner-info" : "banner-warn"}` },
        summary.split("\n").map((line) => el("div", { text: backendText(line) }))
      )
    );
    if (logs.length > 0) {
      step4.appendChild(
        el("div", { className: "banner banner-warn", text: t("cicLogsPrivacyNote") })
      );
      step4.appendChild(
        el("div", {
          className: "notes-box",
          text: logs.map(([name, content]) => `=== ${name} ===\n${content}`).join("\n\n"),
        })
      );
    }
  }

  root.appendChild(step4);
  container.appendChild(root);
}
