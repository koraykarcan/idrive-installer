import {
  clearEl,
  discoverUnits,
  downloadRelease,
  ejectUsbDrive,
  el,
  fetchReleases,
  formatBytes,
  formatError,
  installSshPackage,
  listUsbDrives,
  openExternalUrl,
  prepareNbtUsb,
  probeUnit,
  rebootUnit,
  uninstallSshPackage,
  type DiscoveredUnit,
  type OperationResult,
  type PackageCatalogItem,
  type ReleaseChannel,
  type ReleaseInfo,
  type SshConnectionParams,
  type UnitFamily,
  type UnitProbeResult,
  type UsbDrive,
} from "../api";
import { t } from "../i18n";

export type SshUnitFamily = Exclude<UnitFamily, "cic">;

export interface UnitViewState {
  unit: SshUnitFamily;

  // Step 1: Discover & Connect (password kept in memory only, never stored/logged)
  discovering: boolean;
  discoveredUnits: DiscoveredUnit[];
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

  // Step 3: Package & Release
  selectedPackageId: string;
  transportMode: "ssh" | "usb";
  includeStable: boolean;
  includeBeta: boolean;
  includePrerelease: boolean;
  loadingReleases: boolean;
  releasesLoadedForPkg: string | null;
  releasesOffline: boolean;
  releases: ReleaseInfo[];
  releasesError: string | null;
  selectedReleaseTag: string | null;
  downloadingTag: string | null;
  downloadMessage: string | null;
  downloadError: string | null;

  // Step 4: Actions + USB (for nbt_valinet)
  riskAccepted: boolean;
  usbDrives: UsbDrive[];
  usbLoading: boolean;
  usbLoadedOnce: boolean;
  selectedUsbMount: string | null;
  usbEjecting: boolean;
  busyAction: "install" | "uninstall" | "reboot" | "usb" | null;
  opResult: OperationResult | null;
  opError: string | null;
}

export function createUnitViewState(
  unit: SshUnitFamily,
  defaultPackageId: string
): UnitViewState {
  return {
    unit,
    discovering: false,
    discoveredUnits: [],
    discoverError: null,
    host: "169.254.199.99",
    port: unit === "entrynav2" ? 22 : 22,
    user: "root",
    password: "",
    expectedHostKey: "",
    gatewayIp: null,
    tofuCandidateKey: null,
    tofuErrorDetail: null,

    probing: false,
    probeResult: null,
    probeError: null,

    selectedPackageId: defaultPackageId,
    transportMode: "ssh",
    includeStable: true,
    includeBeta: true,
    includePrerelease: false,
    loadingReleases: false,
    releasesLoadedForPkg: null,
    releasesOffline: false,
    releases: [],
    releasesError: null,
    selectedReleaseTag: null,
    downloadingTag: null,
    downloadMessage: null,
    downloadError: null,

    riskAccepted: false,
    usbDrives: [],
    usbLoading: false,
    usbLoadedOnce: false,
    selectedUsbMount: null,
    usbEjecting: false,
    busyAction: null,
    opResult: null,
    opError: null,
  };
}

function channelLabel(ch: ReleaseChannel): string {
  switch (ch) {
    case "stable":
      return t("badgeStable");
    case "beta":
      return t("badgeBeta");
    case "prerelease":
      return t("badgePrerelease");
  }
}

function channelBadgeClass(ch: ReleaseChannel): string {
  switch (ch) {
    case "stable":
      return "badge badge-success";
    case "beta":
      return "badge badge-beta";
    case "prerelease":
      return "badge badge-warn";
  }
}

function extractHostKeyFingerprint(errMsg: string): string | null {
  const presented = errMsg.match(/presented\s+(SHA256:[A-Za-z0-9+/=_-]+)/);
  if (presented) return presented[1];
  const shaMatch = errMsg.match(/SHA256:[A-Za-z0-9+/=_-]+/);
  if (shaMatch) return shaMatch[0];
  const hexMatch = errMsg.match(/([0-9a-fA-F]{2}:){15,31}[0-9a-fA-F]{2}/);
  if (hexMatch) return hexMatch[0];
  return null;
}

function isHostKeyMismatchError(errMsg: string): boolean {
  const lower = errMsg.toLowerCase();
  return (
    lower.includes("host key") ||
    lower.includes("fingerprint") ||
    lower.includes("tofu")
  );
}

function buildSshParams(state: UnitViewState): SshConnectionParams {
  const key = state.expectedHostKey.trim();
  return {
    host: state.host.trim(),
    port: state.port,
    user: state.user.trim() || "root",
    password: state.password,
    expected_host_key: key ? key : null,
  };
}

function unitHeaderTexts(unit: SshUnitFamily): { title: string; desc: string } {
  switch (unit) {
    case "entrynav2":
      return { title: t("unitEntrynav2Title"), desc: t("unitEntrynav2Desc") };
    case "nbt":
      return { title: t("unitNbtTitle"), desc: t("unitNbtDesc") };
    case "nbtevo":
      return { title: t("unitNbtevoTitle"), desc: t("unitNbtevoDesc") };
  }
}

export function renderUnitView(
  container: HTMLElement,
  state: UnitViewState,
  catalog: PackageCatalogItem[],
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
  const isUntested =
    activePkg?.testing_status === "untested_in_car" ||
    state.unit !== "entrynav2";
  const supportsUsb = activePkg?.transport === "ssh_or_usb";
  const useUsbMode = supportsUsb && state.transportMode === "usb";

  const loadReleasesForCurrent = async (): Promise<void> => {
    if (!state.selectedPackageId) return;
    state.loadingReleases = true;
    state.releasesError = null;
    state.downloadMessage = null;
    state.downloadError = null;
    rerender();
    try {
      const resp = await fetchReleases(
        state.selectedPackageId,
        state.includeStable,
        state.includeBeta,
        state.includePrerelease
      );
      state.releases = resp.releases;
      state.releasesOffline = resp.offline;
      state.releasesLoadedForPkg = state.selectedPackageId;
      if (
        !state.selectedReleaseTag ||
        !state.releases.some((r) => r.tag_name === state.selectedReleaseTag)
      ) {
        state.selectedReleaseTag = state.releases[0]?.tag_name ?? null;
      }
    } catch (err) {
      state.releasesError = formatError(err);
    } finally {
      state.loadingReleases = false;
      rerender();
    }
  };

  const loadUsbDrives = async (): Promise<void> => {
    state.usbLoading = true;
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
      state.opError = formatError(err);
    } finally {
      state.usbLoading = false;
      rerender();
    }
  };

  if (
    state.selectedPackageId &&
    state.releasesLoadedForPkg !== state.selectedPackageId &&
    !state.loadingReleases
  ) {
    state.releasesLoadedForPkg = state.selectedPackageId;
    void loadReleasesForCurrent();
  }

  if (useUsbMode && !state.usbLoadedOnce && !state.usbLoading) {
    state.usbLoadedOnce = true;
    void loadUsbDrives();
  }

  const root = el("div", { className: "view-container" });

  // View Header
  const hdr = unitHeaderTexts(state.unit);
  root.appendChild(
    el("div", { className: "view-header" }, [
      el("div", { className: "view-title-group" }, [
        el("h1", { text: hdr.title }),
        el("p", { text: hdr.desc }),
      ]),
      el("span", {
        className: isUntested ? "badge badge-warn" : "badge badge-beta",
        text: isUntested ? t("badgeUntested") : t("badgeBeta"),
      }),
    ])
  );

  // Car Safety Banner
  root.appendChild(
    el("div", { className: "banner banner-warn" }, [
      el("div", { className: "banner-title", text: t("safetyTitle") }),
      el("div", { text: t("safetyBody") }),
    ])
  );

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
    rerender();
    try {
      state.discoveredUnits = await discoverUnits();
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
      el("div", { className: "banner banner-danger", text: state.discoverError })
    );
  }

  if (state.discoveredUnits.length > 0) {
    step1.appendChild(
      el("div", {
        className: "field-hint",
        text: `${state.discoveredUnits.length} ${t("discoveredCount")}`,
      })
    );
    const list = el("div", { className: "item-list" });
    for (const u of state.discoveredUnits) {
      const isSelected = state.host.trim() === u.ip;
      const row = el("div", {
        className: `list-row${isSelected ? " selected" : ""}`,
      });
      const metaParts = [u.source];
      if (u.ssh_ports_open.length > 0) {
        metaParts.push(`SSH: ${u.ssh_ports_open.join(", ")}`);
      }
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
      row.appendChild(useBtn);
      list.appendChild(row);
    }
    step1.appendChild(list);
  } else {
    step1.appendChild(
      el("div", { className: "field-hint", text: t("discoveredEmpty") })
    );
  }

  // Connection form
  const formGrid = el("div", { className: "form-grid" });

  // Host IP
  const hostInput = el("input", {
    className: "input input-mono",
    attrs: {
      type: "text",
      value: state.host,
      placeholder: t("hostPlaceholder"),
      autocomplete: "off",
    },
  });
  hostInput.addEventListener("input", () => {
    state.host = hostInput.value;
    state.probeResult = null;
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
  portInput.addEventListener("input", () => {
    const parsed = Number.parseInt(portInput.value, 10);
    if (!Number.isNaN(parsed) && parsed > 0 && parsed <= 65535) {
      state.port = parsed;
      state.probeResult = null;
    }
  });
  const port22Btn = el("button", {
    className: state.port === 22 ? "btn btn-sm btn-primary" : "btn btn-sm",
    text: "22",
    attrs: { type: "button" },
  });
  port22Btn.addEventListener("click", () => {
    state.port = 22;
    state.probeResult = null;
    rerender();
  });
  const port31Btn = el("button", {
    className: state.port === 31 ? "btn btn-sm btn-primary" : "btn btn-sm",
    text: "31",
    attrs: { type: "button" },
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

  // TOFU confirmation banner if host key changed
  if (state.tofuErrorDetail) {
    const tofuBox = el("div", { className: "banner banner-danger" }, [
      el("div", { className: "banner-title", text: t("tofuWarningTitle") }),
      el("div", { className: "mono", text: state.tofuErrorDetail }),
    ]);
    const acceptBtn = el("button", {
      className: "btn btn-sm btn-primary",
      text: t("tofuAcceptBtn"),
      attrs: { type: "button", style: "align-self: flex-start; margin-top: 6px;" },
    });
    acceptBtn.addEventListener("click", () => {
      state.expectedHostKey = state.tofuCandidateKey ?? "";
      state.tofuCandidateKey = null;
      state.tofuErrorDetail = null;
      state.probeError = null;
      state.opError = null;
      rerender();
    });
    tofuBox.appendChild(acceptBtn);
    step1.appendChild(tofuBox);
  }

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
      if (isHostKeyMismatchError(msg)) {
        state.tofuErrorDetail = msg;
        state.tofuCandidateKey = extractHostKeyFingerprint(msg);
      }
    } finally {
      state.probing = false;
      rerender();
    }
  });

  const probeBadge = state.probeResult
    ? el("span", {
        className: state.probeResult.matches_expected
          ? "badge badge-success"
          : "badge badge-danger",
        text: state.probeResult.matches_expected
          ? t("badgeMatch")
          : t("badgeMismatch"),
      })
    : null;

  step2.appendChild(
    el("div", { className: "card-header" }, [
      el("div", { className: "btn-row" }, [
        el("h2", { className: "card-title", text: t("step2Title") }),
        probeBadge,
      ]),
      probeBtn,
    ])
  );

  if (state.probeError) {
    step2.appendChild(
      el("div", { className: "banner banner-danger", text: state.probeError })
    );
  }

  if (!state.probeResult) {
    step2.appendChild(
      el("div", { className: "field-hint", text: t("probeNotRun") })
    );
  } else {
    const p = state.probeResult;
    if (!p.matches_expected) {
      step2.appendChild(
        el("div", {
          className: "banner banner-danger",
          text: t("probeMismatchBlock"),
        })
      );
    }

    step2.appendChild(
      el("div", { className: "kv-grid" }, [
        el("div", { className: "kv-item" }, [
          el("span", { className: "kv-label", text: t("probeDetected") }),
          el("span", {
            className: "kv-value mono",
            text: p.detected_unit ?? t("probeUnknown"),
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
            text: p.existing_install ?? t("probeNone"),
          }),
        ]),
      ])
    );

    if (p.warnings.length > 0) {
      step2.appendChild(
        el("div", {
          className: "banner banner-warn",
          text: p.warnings.join("\n"),
        })
      );
    }
  }

  root.appendChild(step2);

  // =========================================================================
  // STEP 3: Package & Release Selection
  // =========================================================================
  const step3 = el("section", { className: "card" });
  const refreshRelBtn = el("button", {
    className: "btn btn-sm",
    text: state.loadingReleases
      ? t("loadingReleases")
      : t("refreshReleasesBtn"),
    attrs: { type: "button" },
  });
  refreshRelBtn.disabled = state.loadingReleases;
  refreshRelBtn.addEventListener("click", () => void loadReleasesForCurrent());

  step3.appendChild(
    el("div", { className: "card-header" }, [
      el("h2", { className: "card-title", text: t("step3Title") }),
      refreshRelBtn,
    ])
  );

  // Package selector cards
  if (unitPackages.length > 0) {
    const pkgGrid = el("div", { className: "pkg-tabs" });
    for (const pkg of unitPackages) {
      const isSelected = pkg.id === state.selectedPackageId;
      const btn = el(
        "button",
        {
          className: `pkg-tab${isSelected ? " active" : ""}`,
          attrs: { type: "button", "aria-pressed": String(isSelected) },
        },
        [
          el("span", { className: "pkg-tab-name", text: pkg.name }),
          el("span", {
            className: "pkg-tab-meta mono",
            text: `${pkg.repo} • ${pkg.license}`,
          }),
        ]
      );
      btn.addEventListener("click", () => {
        if (state.selectedPackageId === pkg.id) return;
        state.selectedPackageId = pkg.id;
        state.releasesLoadedForPkg = null;
        state.releases = [];
        state.selectedReleaseTag = null;
        if (pkg.transport !== "ssh_or_usb") {
          state.transportMode = "ssh";
        }
        rerender();
      });
      pkgGrid.appendChild(btn);
    }
    step3.appendChild(pkgGrid);
  }

  // Transport mode toggle for nbt_valinet (SSH vs USB)
  if (supportsUsb) {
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

    step3.appendChild(
      el("div", { className: "field" }, [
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
      ])
    );
  }

  // Channel filters
  const mkChannelCheck = (
    label: string,
    checked: boolean,
    onChange: (val: boolean) => void
  ): HTMLElement => {
    const input = el("input", { attrs: { type: "checkbox" } });
    input.checked = checked;
    input.addEventListener("change", () => {
      onChange(input.checked);
      void loadReleasesForCurrent();
    });
    return el("label", { className: "checkbox-label" }, [input, label]);
  };

  step3.appendChild(
    el("div", { className: "field" }, [
      el("label", { text: t("channelsLabel") }),
      el("div", { className: "checkbox-row" }, [
        mkChannelCheck(t("channelStable"), state.includeStable, (v) => {
          state.includeStable = v;
        }),
        mkChannelCheck(t("channelBeta"), state.includeBeta, (v) => {
          state.includeBeta = v;
        }),
        mkChannelCheck(t("channelPrerelease"), state.includePrerelease, (v) => {
          state.includePrerelease = v;
        }),
      ]),
    ])
  );

  if (state.releasesOffline) {
    step3.appendChild(
      el("div", { className: "banner banner-info", text: t("offlineNotice") })
    );
  }

  if (state.releasesError) {
    step3.appendChild(
      el("div", { className: "banner banner-danger", text: state.releasesError })
    );
  }

  if (state.downloadMessage) {
    step3.appendChild(
      el("div", {
        className: "banner banner-success",
        text: state.downloadMessage,
      })
    );
  }
  if (state.downloadError) {
    step3.appendChild(
      el("div", {
        className: "banner banner-danger",
        text: state.downloadError,
      })
    );
  }

  // Release list
  const selectedRelease =
    state.releases.find((r) => r.tag_name === state.selectedReleaseTag) ?? null;

  if (state.loadingReleases) {
    step3.appendChild(
      el("div", { className: "field-hint", text: t("loadingReleases") })
    );
  } else if (state.releases.length === 0) {
    step3.appendChild(
      el("div", { className: "field-hint", text: t("noReleasesFound") })
    );
  } else {
    const relList = el("div", { className: "item-list" });
    for (const rel of state.releases) {
      const isSelected = rel.tag_name === state.selectedReleaseTag;
      const row = el("div", {
        className: `list-row${isSelected ? " selected" : ""}`,
      });

      const titleLine = el("div", { className: "list-row-title" }, [
        el("span", { text: `${rel.name || rel.tag_name} (${rel.tag_name})` }),
        el("span", {
          className: channelBadgeClass(rel.channel),
          text: channelLabel(rel.channel),
        }),
        rel.cached_locally
          ? el("span", {
              className: "badge badge-success",
              text: t("badgeCached"),
            })
          : null,
      ]);

      const metaLine = el("div", {
        className: "list-row-meta mono",
        text: `${rel.asset.name} • ${formatBytes(rel.asset.size)}${
          rel.published_at ? ` • ${rel.published_at.slice(0, 10)}` : ""
        }`,
      });

      const actions = el("div", { className: "btn-row" });
      const selectBtn = el("button", {
        className: isSelected ? "btn btn-sm btn-primary" : "btn btn-sm",
        text: t("useCandidate"),
        attrs: { type: "button" },
      });
      selectBtn.addEventListener("click", () => {
        state.selectedReleaseTag = rel.tag_name;
        rerender();
      });

      const preDlBtn = el("button", {
        className: "btn btn-sm",
        text:
          state.downloadingTag === rel.tag_name
            ? t("downloading")
            : t("preDownloadBtn"),
        attrs: { type: "button" },
      });
      preDlBtn.disabled =
        state.downloadingTag !== null ||
        (rel.cached_locally && !rel.asset.download_url);
      preDlBtn.addEventListener("click", async () => {
        state.downloadingTag = rel.tag_name;
        state.downloadMessage = null;
        state.downloadError = null;
        rerender();
        try {
          await downloadRelease(rel);
          rel.cached_locally = true;
          state.downloadMessage = `${t("downloadedOk")} (${rel.tag_name})`;
        } catch (err) {
          state.downloadError = formatError(err);
        } finally {
          state.downloadingTag = null;
          rerender();
        }
      });

      actions.appendChild(selectBtn);
      actions.appendChild(preDlBtn);

      row.appendChild(
        el("div", { className: "list-row-main" }, [titleLine, metaLine])
      );
      row.appendChild(actions);
      relList.appendChild(row);
    }
    step3.appendChild(relList);
  }

  // Selected Release Details (SHA-256 + plain-text notes)
  if (selectedRelease) {
    const detailsBox = el("div", { className: "kv-grid" }, [
      el("div", { className: "kv-item field-full" }, [
        el("span", { className: "kv-label", text: t("releaseSha") }),
        el("span", {
          className: "kv-value mono",
          text: selectedRelease.asset.sha256 ?? "—",
        }),
      ]),
      el("div", { className: "kv-item" }, [
        el("span", { className: "kv-label", text: t("releaseSize") }),
        el("span", {
          className: "kv-value mono",
          text: formatBytes(selectedRelease.asset.size),
        }),
      ]),
      el("div", { className: "kv-item" }, [
        el("span", { className: "kv-label", text: t("aboutRepo") }),
        (() => {
          const ghBtn = el("button", {
            className: "btn btn-sm",
            text: t("openOnGithub"),
            attrs: { type: "button", style: "align-self: flex-start;" },
          });
          ghBtn.addEventListener("click", () => {
            if (selectedRelease.html_url) {
              void openExternalUrl(selectedRelease.html_url);
            }
          });
          return ghBtn;
        })(),
      ]),
    ]);
    step3.appendChild(detailsBox);

    step3.appendChild(
      el("div", { className: "field" }, [
        el("label", { text: t("releaseNotesTitle") }),
        el("div", {
          className: "notes-box",
          text: selectedRelease.notes.trim() || t("noReleaseNotes"),
        }),
      ])
    );
  }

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

  // Untested-in-car risk confirmation checkbox
  if (isUntested) {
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

  const riskOk = !isUntested || state.riskAccepted;

  if (useUsbMode) {
    // USB Stick Mode for valinet/nbt-aacp
    const usbRefreshBtn = el("button", {
      className: "btn btn-sm",
      text: state.usbLoading ? t("usbScanning") : t("usbRefreshBtn"),
      attrs: { type: "button" },
    });
    usbRefreshBtn.disabled = state.usbLoading;
    usbRefreshBtn.addEventListener("click", () => void loadUsbDrives());

    step4.appendChild(
      el("div", { className: "card-header" }, [
        el("span", { className: "kv-label", text: t("usbTitle") }),
        usbRefreshBtn,
      ])
    );

    if (state.usbDrives.length === 0) {
      step4.appendChild(
        el("div", { className: "field-hint", text: t("usbEmpty") })
      );
    } else {
      const usbList = el("div", { className: "item-list" });
      for (const d of state.usbDrives) {
        const isSel = state.selectedUsbMount === d.mount_point;
        const row = el("div", {
          className: `list-row${isSel ? " selected" : ""}`,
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
          className: isSel ? "btn btn-sm btn-primary" : "btn btn-sm",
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
          state.opError = null;
          rerender();
          try {
            const msg = await ejectUsbDrive(d.mount_point || d.id);
            state.opResult = {
              success: true,
              message: msg,
              verified: true,
              requires_reboot: false,
              host_key_fingerprint: null,
              details: [],
            };
            await loadUsbDrives();
          } catch (err) {
            state.opError = formatError(err);
          } finally {
            state.usbEjecting = false;
            rerender();
          }
        });

        actions.appendChild(selBtn);
        actions.appendChild(ejectBtn);
        row.appendChild(actions);
        usbList.appendChild(row);
      }
      step4.appendChild(usbList);
    }

    const selDrive = state.usbDrives.find(
      (d) => d.mount_point === state.selectedUsbMount
    );
    if (selDrive && !selDrive.is_fat32) {
      step4.appendChild(
        el("div", { className: "banner banner-danger", text: t("usbFat32Warn") })
      );
    }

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
    const probeMatched = Boolean(state.probeResult?.matches_expected);
    const canInstall =
      state.busyAction === null &&
      probeMatched &&
      riskOk &&
      selectedRelease !== null &&
      state.host.trim().length > 0;
    const canUninstall =
      state.busyAction === null &&
      probeMatched &&
      riskOk &&
      state.host.trim().length > 0;

    if (!probeMatched) {
      step4.appendChild(
        el("div", { className: "field-hint", text: t("probeRequiredHint") })
      );
    } else if (!selectedRelease) {
      step4.appendChild(
        el("div", { className: "field-hint", text: t("releaseRequiredHint") })
      );
    } else if (!riskOk) {
      step4.appendChild(
        el("div", { className: "field-hint", text: t("riskCheckRequiredHint") })
      );
    }

    const installBtn = el("button", {
      className: "btn btn-primary",
      text:
        state.busyAction === "install" ? t("installing") : t("installBtn"),
      attrs: { type: "button" },
    });
    installBtn.disabled = !canInstall;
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
        if (isHostKeyMismatchError(msg)) {
          state.tofuErrorDetail = msg;
          state.tofuCandidateKey = extractHostKeyFingerprint(msg);
        }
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
    uninstallBtn.disabled = !canUninstall;
    uninstallBtn.addEventListener("click", async () => {
      state.busyAction = "uninstall";
      state.opError = null;
      state.opResult = null;
      rerender();
      try {
        state.opResult = await uninstallSshPackage(
          buildSshParams(state),
          state.unit,
          state.selectedPackageId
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
      state.opError = null;
      state.opResult = null;
      rerender();
      try {
        const sshParams = state.host.trim() ? buildSshParams(state) : null;
        state.opResult = await rebootUnit(sshParams, state.gatewayIp);
      } catch (err) {
        state.opError = formatError(err);
      } finally {
        state.busyAction = null;
        rerender();
      }
    });

    step4.appendChild(
      el("div", { className: "btn-row" }, [installBtn, uninstallBtn, rebootBtn])
    );
    step4.appendChild(
      el("div", { className: "field-hint", text: t("rebootHint") })
    );
  }

  // Operation Result / Error
  if (state.opError) {
    step4.appendChild(
      el("div", { className: "banner banner-danger", text: state.opError })
    );
  }
  if (state.opResult) {
    const r = state.opResult;
    const banner = el(
      "div",
      {
        className: r.success ? "banner banner-success" : "banner banner-danger",
      },
      [el("div", { className: "banner-title", text: r.message })]
    );
    if (r.details.length > 0) {
      banner.appendChild(
        el("div", { className: "notes-box", text: r.details.join("\n") })
      );
    }
    step4.appendChild(banner);
  }

  root.appendChild(step4);
  container.appendChild(root);
}
