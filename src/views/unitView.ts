import { repoLinks, unitTitle } from "../credits";
import {
  clearEl,
  discoverUnits,
  el,
  formatError,
  installSshPackage,
  prepareNbtUsb,
  probeUnit,
  rebootUnit,
  uninstallSshPackage,
  type Discovery,
  type NbtCheckReport,
  type OnlineStep,
  type OperationResult,
  type PackageCatalogItem,
  type SavedUnitLogs,
  type SshConnectionParams,
  type UnitFamily,
  type UnitProbeResult,
} from "../api";
import { backendText } from "../backendText";
import { renderOperationBanner, renderSafetyBanner } from "../components/banners";
import { renderCheckCard } from "../components/checkCard";
import { renderOffStickCard } from "../components/offStickCard";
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
import { renderExtraAppsCard } from "./extraAppsView";
import { guideLink, unitWarning } from "./guideView";
import { CONNECTION_HELP, canBeHeadUnit } from "../unitFinder";
import { openPageLabel, portsText, unitDisplayName, type UnitConnection } from "./identifyView";

export type SshUnitFamily = Exclude<UnitFamily, "cic">;

function defaultHost(unit: SshUnitFamily): string {
  return unit === "entrynav2" ? "169.254.1.0" : "169.254.199.99";
}

export interface UnitViewState extends ReleasePickerState, UsbPickerState {
  unit: SshUnitFamily;

  // Step 1: Discover & Connect (password kept in memory only, never stored/logged)
  discovering: boolean;
  /** What the last search has shown. */
  discovery: Discovery | null;
  discoverError: string | null;
  host: string;
  port: number;
  user: string;
  password: string;
  expectedHostKey: string;
  gatewayIp: string | null;
  tofuCandidateKey: string | null;
  tofuErrorDetail: string | null;

  // Step 2: Probe
  probing: boolean;
  probeResult: UnitProbeResult | null;
  probeError: string | null;

  // Step 3: Transport mode (nbt_valinet)
  transportMode: "ssh" | "usb";

  // Step 4: Actions
  riskAccepted: boolean;
  busyAction: "install" | "uninstall" | "reboot" | "usb" | "check" | "logs" | "online" | "off_stick" | null;
  opResult: OperationResult | null;
  opError: string | null;

  // Check of an installed package (NBT) and the logs of the head unit
  checkReport: NbtCheckReport | null;
  savedLogs: SavedUnitLogs | null;
  checkError: string | null;

  // BMW online services after the SSH unlock file (NBT)
  onlineStep: OnlineStep | null;
  onlineConfirmed: boolean;
  onlineResult: OperationResult | null;
  onlineError: string | null;

  // Emergency USB stick (NBT)
  offStickOpen: boolean;
  offStickResult: OperationResult | null;
  offStickError: string | null;
}

/** Fills a unit page with a connection that was already made and identified elsewhere. */
export function applyConnection(state: UnitViewState, conn: UnitConnection): void {
  const sameHost = state.host.trim() === conn.host;
  // A fingerprint already trusted for this address stays, so a changed key is still reported.
  if (!sameHost || !state.expectedHostKey.trim()) {
    state.expectedHostKey = conn.hostKey;
  }
  state.host = conn.host;
  state.port = conn.port;
  state.user = conn.user;
  state.password = conn.password;
  state.gatewayIp = conn.gatewayIp;
  state.tofuCandidateKey = null;
  state.tofuErrorDetail = null;
  state.probeError = null;
  state.probeResult = {
    ...conn.probe,
    matches_expected: conn.probe.detected_unit === state.unit,
    warnings: conn.probe.warnings.filter((w) => !w.startsWith("Unit mismatch")),
  };
}

export interface UnitViewNav {
  onOpenUnit: (unit: UnitFamily, connection: UnitConnection) => void;
  onIdentify: () => void;
  onOpenGuide: () => void;
  onOpenExtraApps: () => void;
  /**
   * An installation or removal runs on another unit page. This is only a hint: the Rust side refuses a
   * second one and says why. If a command crashes there, its page stays busy although nothing runs any more.
   */
  busyElsewhere: boolean;
}

/** Whether an installation or removal runs on the page of another unit than `unit`. */
export function isBusyElsewhere(
  unit: UnitFamily,
  pages: Pick<UnitViewState, "unit" | "busyAction">[]
): boolean {
  return pages.some(
    (page) => page.unit !== unit && (page.busyAction === "install" || page.busyAction === "uninstall")
  );
}

export function createUnitViewState(
  unit: SshUnitFamily,
  defaultPackageId: string
): UnitViewState {
  return {
    ...createReleasePickerState(defaultPackageId),
    ...createUsbPickerState(),
    unit,
    discovering: false,
    discovery: null,
    discoverError: null,
    host: defaultHost(unit),
    port: 22,
    user: "root",
    password: "",
    expectedHostKey: "",
    gatewayIp: null,
    tofuCandidateKey: null,
    tofuErrorDetail: null,

    probing: false,
    probeResult: null,
    probeError: null,

    transportMode: "ssh",

    riskAccepted: false,
    busyAction: null,
    opResult: null,
    opError: null,

    checkReport: null,
    savedLogs: null,
    checkError: null,

    onlineStep: null,
    onlineConfirmed: false,
    onlineResult: null,
    onlineError: null,

    offStickOpen: false,
    offStickResult: null,
    offStickError: null,
  };
}

/** The new key in a host key error. Any other key in it is the old one. */
function extractHostKeyFingerprint(errMsg: string): string | null {
  return errMsg.match(/head unit presented (SHA256:[A-Za-z0-9+/=]+)/)?.[1] ?? null;
}

/** Only the start counts: the rest of an error can hold text that comes from the head unit. */
export function isHostKeyMismatchError(errMsg: string): boolean {
  return errMsg.startsWith("HOST_KEY_MISMATCH:");
}

/** Shows the user a changed host key. Other errors change nothing here. */
export function noteHostKeyMismatch(state: UnitViewState, errMsg: string): void {
  if (!isHostKeyMismatchError(errMsg)) return;
  state.tofuErrorDetail = errMsg;
  state.tofuCandidateKey = extractHostKeyFingerprint(errMsg);
}

export function buildSshParams(state: UnitViewState): SshConnectionParams {
  const key = state.expectedHostKey.trim();
  return {
    host: state.host.trim(),
    port: state.port,
    user: state.user.trim() || "root",
    password: state.password,
    expected_host_key: key ? key : null,
  };
}

/** The confirmation of a changed host key, if there is one to confirm. */
export function renderTofuBanner(state: UnitViewState, rerender: () => void): HTMLElement | null {
  if (!state.tofuErrorDetail) return null;
  const tofuBox = el("div", { className: "banner banner-danger" }, [
    el("div", { className: "banner-title", text: t("tofuWarningTitle") }),
    el("div", { className: "mono", text: backendText(state.tofuErrorDetail) }),
  ]);
  const newKey = state.tofuCandidateKey;
  if (newKey) {
    const acceptBtn = el("button", {
      className: "btn btn-sm btn-primary",
      text: t("tofuAcceptBtn"),
      attrs: {
        type: "button",
        style: "align-self: flex-start; margin-top: 6px;",
      },
    });
    acceptBtn.addEventListener("click", () => {
      state.expectedHostKey = newKey;
      state.tofuCandidateKey = null;
      state.tofuErrorDetail = null;
      state.probeError = null;
      state.opError = null;
      rerender();
    });
    tofuBox.appendChild(acceptBtn);
  }
  return tofuBox;
}

function unitHeaderTexts(unit: SshUnitFamily): { title: string; desc: string } {
  switch (unit) {
    case "entrynav2":
      return { title: t("unitEntrynav2Title"), desc: t("unitEntrynav2Desc") };
    case "nbt":
      return { title: t("unitNbtTitle"), desc: t("unitNbtDesc") };
    case "nbtevo":
      return { title: t("unitNbtevoTitle"), desc: t("unitNbtevoDesc") };
    case "nbtevo_id4":
      return { title: t("unitNbtevoId4Title"), desc: t("unitNbtevoId4Desc") };
  }
}

export function renderUnitView(
  container: HTMLElement,
  state: UnitViewState,
  catalog: PackageCatalogItem[],
  nav: UnitViewNav,
  rerender: () => void
): void {
  clearEl(container);

  const unitPackages = catalog.filter((p) => p.unit === state.unit);
  if (
    unitPackages.length > 0 &&
    !unitPackages.some((p) => p.id === state.selectedPackageId)
  ) {
    state.selectedPackageId = unitPackages[0].id;
  }
  const activePkg =
    unitPackages.find((p) => p.id === state.selectedPackageId) ?? null;
  const requiresRiskAck = activePkg?.testing_status === "beta";
  const supportsUsb = activePkg?.transport === "ssh_or_usb";
  const useUsbMode = supportsUsb && state.transportMode === "usb";

  if (
    state.selectedPackageId &&
    state.releasesLoadedForPkg !== state.selectedPackageId
  ) {
    state.releasesLoadedForPkg = state.selectedPackageId;
    void loadReleasesForState(state, { rerender });
  }

  if (useUsbMode && !state.usbLoadedOnce && !state.usbLoading) {
    state.usbLoadedOnce = true;
    void loadUsbDrivesForState(state, {
      onError: (msg) => {
        state.opError = msg;
      },
      rerender,
    });
  }

  const root = el("div", { className: "view-container" });

  // Callbacks registered by Step 2 and Step 4 so host/port edits sync UI in place
  const syncProbeListeners: Array<() => void> = [];
  const notifyProbeStateChanged = (): void => {
    for (const fn of syncProbeListeners) fn();
  };

  // View Header
  const hdr = unitHeaderTexts(state.unit);
  const notSureBtn = el("button", {
    className: "link-btn",
    text: t("identifyNotSure"),
    attrs: { type: "button" },
  });
  notSureBtn.addEventListener("click", nav.onIdentify);
  root.appendChild(
    el("div", { className: "view-header" }, [
      el("div", { className: "view-title-group" }, [
        unitTitle(hdr.title, catalog, state.unit),
        el("p", { text: hdr.desc }),
        el("div", { className: "link-row" }, [notSureBtn, guideLink(nav.onOpenGuide)]),
      ]),
      el("span", {
        className: "badge badge-beta",
        text: t("badgeBeta"),
      }),
    ])
  );

  root.appendChild(renderSafetyBanner());
  const warning = unitWarning(state.unit);
  if (warning) root.appendChild(warning);

  // =========================================================================
  // STEP 1: Find & Connect
  // =========================================================================
  const step1 = el("section", { className: "card" });
  const discoverBtn = el("button", {
    className: "btn btn-primary btn-sm",
    text: state.discovering ? t("discovering") : t("discoverBtn"),
    attrs: { type: "button" },
  });
  discoverBtn.disabled = state.discovering;
  discoverBtn.addEventListener("click", async () => {
    state.discovering = true;
    state.discoverError = null;
    state.discovery = null;
    rerender();
    try {
      state.discovery = await discoverUnits();
    } catch (err) {
      state.discoverError = formatError(err);
    } finally {
      state.discovering = false;
      rerender();
    }
  });

  step1.appendChild(
    el("div", { className: "card-header" }, [
      el("h2", { className: "card-title", text: t("step1Title") }),
      discoverBtn,
    ])
  );

  if (state.discoverError) {
    step1.appendChild(
      el("div", { className: "banner banner-danger", text: backendText(state.discoverError) })
    );
  }

  const units = state.discovery?.units ?? [];
  const help = state.discovery && CONNECTION_HELP[state.discovery.state];
  if (help) {
    step1.appendChild(el("div", { className: "banner banner-warn", text: t(help) }));
  } else if (state.discovery) {
    const ready = units.filter((u) => u.ssh_ports_open.length > 0).length;
    step1.appendChild(el("div", { className: "field-hint", text: `${ready} ${t("discoveredCount")}` }));
  } else if (!state.discovering) {
    step1.appendChild(el("div", { className: "field-hint", text: t("discoveredEmpty") }));
  }

  if (units.length > 0) {
    const list = el("div", { className: "item-list" });
    for (const u of units) {
      const isSelected = state.host.trim() === u.ip;
      const row = el("div", {
        className: `list-row${isSelected ? " selected" : ""}`,
      });
      const metaParts = [u.source, portsText(u)];
      if (u.vin) metaParts.push(`VIN: ${u.vin}`);
      if (u.gateway_ip) metaParts.push(`GW: ${u.gateway_ip}`);

      const main = el("div", { className: "list-row-main" }, [
        el("div", { className: "list-row-title mono", text: u.ip }),
        el("div", { className: "list-row-meta", text: metaParts.join(" • ") }),
      ]);

      const useBtn = el("button", {
        className: isSelected ? "btn btn-sm btn-primary" : "btn btn-sm",
        text: t("useCandidate"),
        attrs: { type: "button" },
      });
      useBtn.addEventListener("click", () => {
        state.host = u.ip;
        if (u.ssh_ports_open.length > 0) {
          state.port = u.ssh_ports_open[0];
        }
        state.gatewayIp = u.gateway_ip;
        state.probeResult = null;
        rerender();
      });

      row.appendChild(main);
      if (canBeHeadUnit(u)) row.appendChild(useBtn);
      list.appendChild(row);
    }
    step1.appendChild(list);
  }

  // Connection form
  const formGrid = el("div", { className: "form-grid" });

  // Host IP
  const hostInput = el("input", {
    className: "input input-mono",
    attrs: {
      type: "text",
      value: state.host,
      placeholder: defaultHost(state.unit),
      autocomplete: "off",
    },
  });
  hostInput.addEventListener("input", () => {
    state.host = hostInput.value;
    state.probeResult = null;
    notifyProbeStateChanged();
  });
  formGrid.appendChild(
    el("div", { className: "field" }, [
      el("label", { text: t("hostLabel") }),
      hostInput,
    ])
  );

  // Port (22 / 31 quick select + number input)
  const portInput = el("input", {
    className: "input input-mono",
    attrs: {
      type: "number",
      min: "1",
      max: "65535",
      value: String(state.port),
    },
  });
  const port22Btn = el("button", {
    className: state.port === 22 ? "btn btn-sm btn-primary" : "btn btn-sm",
    text: "22",
    attrs: { type: "button" },
  });
  const port31Btn = el("button", {
    className: state.port === 31 ? "btn btn-sm btn-primary" : "btn btn-sm",
    text: "31",
    attrs: { type: "button" },
  });
  portInput.addEventListener("input", () => {
    const parsed = Number.parseInt(portInput.value, 10);
    if (!Number.isNaN(parsed) && parsed > 0 && parsed <= 65535) {
      state.port = parsed;
      state.probeResult = null;
      port22Btn.className =
        state.port === 22 ? "btn btn-sm btn-primary" : "btn btn-sm";
      port31Btn.className =
        state.port === 31 ? "btn btn-sm btn-primary" : "btn btn-sm";
      notifyProbeStateChanged();
    }
  });
  port22Btn.addEventListener("click", () => {
    state.port = 22;
    state.probeResult = null;
    rerender();
  });
  port31Btn.addEventListener("click", () => {
    state.port = 31;
    state.probeResult = null;
    rerender();
  });
  formGrid.appendChild(
    el("div", { className: "field" }, [
      el("label", { text: t("portLabel") }),
      el("div", { className: "input-row" }, [portInput, port22Btn, port31Btn]),
    ])
  );

  // User
  const userInput = el("input", {
    className: "input input-mono",
    attrs: { type: "text", value: state.user, autocomplete: "off" },
  });
  userInput.addEventListener("input", () => {
    state.user = userInput.value;
  });
  formGrid.appendChild(
    el("div", { className: "field" }, [
      el("label", { text: t("userLabel") }),
      userInput,
    ])
  );

  // Password (never stored, never logged)
  const passInput = el("input", {
    className: "input",
    attrs: {
      type: "password",
      value: state.password,
      placeholder: t("passwordPlaceholder"),
      autocomplete: "off",
    },
  });
  passInput.addEventListener("input", () => {
    state.password = passInput.value;
  });
  formGrid.appendChild(
    el("div", { className: "field" }, [
      el("label", { text: t("passwordLabel") }),
      passInput,
      el("span", {
        className: "field-hint",
        text:
          state.unit === "nbtevo"
            ? t("passwordHintEvo")
            : t("passwordHintDefault"),
      }),
    ])
  );

  // Expected Host Key (TOFU)
  const hkInput = el("input", {
    className: "input input-mono",
    attrs: {
      type: "text",
      value: state.expectedHostKey,
      placeholder: t("hostKeyPlaceholder"),
      autocomplete: "off",
    },
  });
  hkInput.addEventListener("input", () => {
    state.expectedHostKey = hkInput.value;
  });
  const hkClearBtn = el("button", {
    className: "btn btn-sm",
    text: t("hostKeyClear"),
    attrs: { type: "button" },
  });
  hkClearBtn.addEventListener("click", () => {
    state.expectedHostKey = "";
    state.tofuCandidateKey = null;
    state.tofuErrorDetail = null;
    rerender();
  });
  formGrid.appendChild(
    el("div", { className: "field field-full" }, [
      el("label", { text: t("hostKeyLabel") }),
      el("div", { className: "input-row" }, [hkInput, hkClearBtn]),
    ])
  );

  step1.appendChild(formGrid);

  const tofuBox = renderTofuBanner(state, rerender);
  if (tofuBox) step1.appendChild(tofuBox);

  root.appendChild(step1);

  // =========================================================================
  // STEP 2: Compatibility Check (Probe)
  // =========================================================================
  const step2 = el("section", { className: "card" });
  const probeBtn = el("button", {
    className: "btn btn-primary btn-sm",
    text: state.probing ? t("probing") : t("probeBtn"),
    attrs: { type: "button" },
  });
  probeBtn.disabled = state.probing || !state.host.trim();
  probeBtn.addEventListener("click", async () => {
    state.probing = true;
    state.probeError = null;
    state.tofuCandidateKey = null;
    state.tofuErrorDetail = null;
    rerender();
    try {
      const res = await probeUnit(buildSshParams(state), state.unit);
      state.probeResult = res;
      if (!state.expectedHostKey.trim() && res.host_key_fingerprint) {
        state.expectedHostKey = res.host_key_fingerprint;
      }
    } catch (err) {
      const msg = formatError(err);
      state.probeError = msg;
      noteHostKeyMismatch(state, msg);
    } finally {
      state.probing = false;
      rerender();
    }
  });

  const probeTitleRow = el("div", { className: "btn-row" }, [
    el("h2", { className: "card-title", text: t("step2Title") }),
  ]);
  const probeBadgeSlot = el("span", {
    className: state.probeResult?.matches_expected
      ? "badge badge-success"
      : "badge badge-danger",
    text: state.probeResult
      ? state.probeResult.matches_expected
        ? t("badgeMatch")
        : t("badgeMismatch")
      : "",
  });
  if (!state.probeResult) {
    probeBadgeSlot.style.display = "none";
  }
  probeTitleRow.appendChild(probeBadgeSlot);

  step2.appendChild(
    el("div", { className: "card-header" }, [probeTitleRow, probeBtn])
  );

  if (state.probeError) {
    step2.appendChild(
      el("div", { className: "banner banner-danger", text: backendText(state.probeError) })
    );
  }

  const probeBody = el("div", {
    attrs: { style: "display: flex; flex-direction: column; gap: 14px;" },
  });

  const renderProbeBody = (): void => {
    clearEl(probeBody);
    if (!state.probeResult) {
      probeBadgeSlot.style.display = "none";
      probeBody.appendChild(
        el("div", { className: "field-hint", text: t("probeNotRun") })
      );
      return;
    }

    const p = state.probeResult;
    probeBadgeSlot.style.display = "";
    probeBadgeSlot.className = p.matches_expected
      ? "badge badge-success"
      : "badge badge-danger";
    probeBadgeSlot.textContent = p.matches_expected
      ? t("badgeMatch")
      : t("badgeMismatch");

    if (!p.matches_expected) {
      const mismatch = el("div", { className: "banner banner-danger" }, [
        el("div", { text: t("probeMismatchBlock") }),
      ]);
      const actual = p.detected_unit;
      if (actual) {
        const switchBtn = el("button", {
          className: "btn btn-sm btn-primary",
          text: openPageLabel(actual),
          attrs: { type: "button" },
        });
        switchBtn.addEventListener("click", () => {
          nav.onOpenUnit(actual, {
            host: state.host.trim(),
            port: state.port,
            user: state.user.trim() || "root",
            password: state.password,
            hostKey: p.host_key_fingerprint,
            gatewayIp: state.gatewayIp,
            probe: p,
          });
        });
        mismatch.appendChild(
          el("div", { className: "btn-row banner-actions" }, [switchBtn])
        );
      }
      probeBody.appendChild(mismatch);
    }

    probeBody.appendChild(
      el("div", { className: "kv-grid" }, [
        el("div", { className: "kv-item" }, [
          el("span", { className: "kv-label", text: t("probeDetected") }),
          el("span", {
            className: "kv-value mono",
            text: p.detected_unit
              ? unitDisplayName(p.detected_unit)
              : t("probeUnknown"),
          }),
        ]),
        el("div", { className: "kv-item" }, [
          el("span", { className: "kv-label", text: t("probeArch") }),
          el("span", { className: "kv-value mono", text: p.arch }),
        ]),
        el("div", { className: "kv-item field-full" }, [
          el("span", { className: "kv-label", text: t("probeOs") }),
          el("span", { className: "kv-value mono", text: p.os_info }),
        ]),
        el("div", { className: "kv-item field-full" }, [
          el("span", { className: "kv-label", text: t("probeHostKey") }),
          el("span", {
            className: "kv-value mono",
            text: p.host_key_fingerprint,
          }),
        ]),
        el("div", { className: "kv-item" }, [
          el("span", { className: "kv-label", text: t("probeFreeSpace") }),
          el("span", {
            className: "kv-value mono",
            text:
              p.free_space_mb !== null
                ? `${p.free_space_mb} MB`
                : t("probeUnknown"),
          }),
        ]),
        el("div", { className: "kv-item" }, [
          el("span", { className: "kv-label", text: t("probeExisting") }),
          el("span", {
            className: "kv-value",
            text: p.existing_install ? backendText(p.existing_install) : t("probeNone"),
          }),
        ]),
      ])
    );

    if (p.warnings.length > 0) {
      probeBody.appendChild(
        el("div", {
          className: "banner banner-warn",
          text: p.warnings.map(backendText).join("\n"),
        })
      );
    }
  };

  renderProbeBody();
  step2.appendChild(probeBody);

  syncProbeListeners.push(() => {
    probeBtn.disabled = state.probing || !state.host.trim();
    renderProbeBody();
  });

  root.appendChild(step2);

  // =========================================================================
  // STEP 3: Package & Release Selection
  // =========================================================================
  const { card: step3, selectedRelease } = renderReleasePickerCard(state, {
    title: t("step3Title"),
    packages: unitPackages,
    showPublishedDate: true,
    onPackageSelected: (pkg) => {
      if (pkg.transport !== "ssh_or_usb") {
        state.transportMode = "ssh";
      }
    },
    extraControlsAfterPackages: () => {
      if (!supportsUsb) return null;
      const sshRadio = el("input", {
        attrs: { type: "radio", name: `transport-${state.unit}`, value: "ssh" },
      });
      sshRadio.checked = state.transportMode === "ssh";
      sshRadio.addEventListener("change", () => {
        state.transportMode = "ssh";
        rerender();
      });

      const usbRadio = el("input", {
        attrs: { type: "radio", name: `transport-${state.unit}`, value: "usb" },
      });
      usbRadio.checked = state.transportMode === "usb";
      usbRadio.addEventListener("change", () => {
        state.transportMode = "usb";
        rerender();
      });

      return el("div", { className: "field" }, [
        el("label", { text: t("transportLabel") }),
        el("div", { className: "checkbox-row" }, [
          el("label", { className: "checkbox-label" }, [
            sshRadio,
            t("transportSsh"),
          ]),
          el("label", { className: "checkbox-label" }, [
            usbRadio,
            t("transportUsb"),
          ]),
        ]),
      ]);
    },
    rerender,
  });

  const links = repoLinks(unitPackages);
  if (links) step3.appendChild(links);

  root.appendChild(step3);

  // =========================================================================
  // STEP 4: Install / Uninstall & Reboot (or USB Stick for nbt_valinet)
  // =========================================================================
  const step4 = el("section", { className: "card" });
  step4.appendChild(
    el("div", { className: "card-header" }, [
      el("h2", { className: "card-title", text: t("step4Title") }),
    ])
  );

  // Beta risk confirmation checkbox
  if (requiresRiskAck) {
    const riskInput = el("input", { attrs: { type: "checkbox" } });
    riskInput.checked = state.riskAccepted;
    riskInput.addEventListener("change", () => {
      state.riskAccepted = riskInput.checked;
      rerender();
    });
    step4.appendChild(
      el("div", { className: "banner banner-warn" }, [
        el("label", { className: "checkbox-label" }, [
          riskInput,
          t("untestedRiskCheck"),
        ]),
      ])
    );
  }

  const riskOk = !requiresRiskAck || state.riskAccepted;

  if (useUsbMode) {
    // USB Stick Mode for valinet/nbt-aacp
    const selDrive = appendUsbPicker(step4, state, {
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

    const prepUsbBtn = el("button", {
      className: "btn btn-primary",
      text:
        state.busyAction === "usb"
          ? t("preparingUsb")
          : t("prepareNbtUsbBtn"),
      attrs: { type: "button" },
    });
    prepUsbBtn.disabled =
      state.busyAction !== null ||
      !riskOk ||
      !selectedRelease ||
      !selDrive ||
      !selDrive.is_fat32;
    prepUsbBtn.addEventListener("click", async () => {
      if (!selectedRelease || !selDrive) return;
      state.busyAction = "usb";
      state.opError = null;
      state.opResult = null;
      rerender();
      try {
        state.opResult = await prepareNbtUsb(
          selectedRelease,
          selDrive.mount_point
        );
      } catch (err) {
        state.opError = formatError(err);
      } finally {
        state.busyAction = null;
        rerender();
      }
    });

    step4.appendChild(el("div", { className: "btn-row" }, [prepUsbBtn]));
  } else {
    // SSH Mode: Install, Uninstall, and Explicit Separate Reboot
    const hintEl = el("div", { className: "field-hint" });

    const installBtn = el("button", {
      className: "btn btn-primary",
      text:
        state.busyAction === "install" ? t("installing") : t("installBtn"),
      attrs: { type: "button" },
    });
    installBtn.addEventListener("click", async () => {
      if (!selectedRelease) return;
      state.busyAction = "install";
      state.opError = null;
      state.opResult = null;
      rerender();
      try {
        state.opResult = await installSshPackage(
          buildSshParams(state),
          state.unit,
          state.selectedPackageId,
          selectedRelease
        );
      } catch (err) {
        const msg = formatError(err);
        state.opError = msg;
        noteHostKeyMismatch(state, msg);
      } finally {
        state.busyAction = null;
        rerender();
      }
    });

    const uninstallBtn = el("button", {
      className: "btn btn-danger",
      text:
        state.busyAction === "uninstall"
          ? t("uninstalling")
          : t("uninstallBtn"),
      attrs: { type: "button" },
    });
    uninstallBtn.addEventListener("click", async () => {
      state.busyAction = "uninstall";
      state.opError = null;
      state.opResult = null;
      rerender();
      try {
        state.opResult = await uninstallSshPackage(
          buildSshParams(state),
          state.unit,
          state.selectedPackageId,
          selectedRelease
        );
      } catch (err) {
        state.opError = formatError(err);
      } finally {
        state.busyAction = null;
        rerender();
      }
    });

    const rebootBtn = el("button", {
      className: "btn",
      text: state.busyAction === "reboot" ? t("rebooting") : t("rebootBtn"),
      attrs: { type: "button" },
    });
    rebootBtn.disabled = state.busyAction !== null;
    rebootBtn.addEventListener("click", async () => {
      state.busyAction = "reboot";
      state.tofuCandidateKey = null;
      state.tofuErrorDetail = null;
      state.opError = null;
      state.opResult = null;
      rerender();
      try {
        const sshParams = state.host.trim() ? buildSshParams(state) : null;
        state.opResult = await rebootUnit(sshParams, state.unit, state.gatewayIp);
      } catch (err) {
        const msg = formatError(err);
        state.opError = msg;
        noteHostKeyMismatch(state, msg);
      } finally {
        state.busyAction = null;
        rerender();
      }
    });

    const syncStep4SshControls = (): void => {
      const probeMatched = Boolean(state.probeResult?.matches_expected);
      const hasHost = state.host.trim().length > 0;
      installBtn.disabled = !(
        state.busyAction === null &&
        probeMatched &&
        riskOk &&
        selectedRelease !== null &&
        hasHost
      );
      uninstallBtn.disabled = !(
        state.busyAction === null &&
        probeMatched &&
        riskOk &&
        hasHost
      );

      if (!probeMatched) {
        hintEl.textContent = t("probeRequiredHint");
        hintEl.style.display = "";
      } else if (!selectedRelease) {
        hintEl.textContent = t("releaseRequiredHint");
        hintEl.style.display = "";
      } else if (!riskOk) {
        hintEl.textContent = t("riskCheckRequiredHint");
        hintEl.style.display = "";
      } else {
        hintEl.textContent = "";
        hintEl.style.display = "none";
      }
    };

    syncStep4SshControls();
    syncProbeListeners.push(syncStep4SshControls);

    if (nav.busyElsewhere) {
      step4.appendChild(el("div", { className: "field-hint", text: t("busyElsewhereHint") }));
    }
    step4.appendChild(hintEl);
    step4.appendChild(
      el("div", { className: "btn-row" }, [installBtn, uninstallBtn, rebootBtn])
    );
    step4.appendChild(
      el("div", { className: "field-hint", text: t("rebootHint") })
    );
  }

  // Operation Result / Error
  const opBanner = renderOperationBanner(state.opResult, state.opError);
  if (opBanner) step4.appendChild(opBanner);

  root.appendChild(step4);

  root.appendChild(
    renderCheckCard(state, {
      params: () => {
        state.tofuCandidateKey = null;
        state.tofuErrorDetail = null;
        return buildSshParams(state);
      },
      onHostKey: (fingerprint) => {
        if (!state.expectedHostKey.trim()) state.expectedHostKey = fingerprint;
      },
      onError: (msg) => {
        noteHostKeyMismatch(state, msg);
      },
      rerender,
    })
  );
  if (state.unit === "nbt") root.appendChild(renderOffStickCard(state, rerender));
  if (state.unit === "nbtevo" || state.unit === "entrynav2") {
    root.appendChild(renderExtraAppsCard(nav.onOpenExtraApps));
  }
  container.appendChild(root);
}
