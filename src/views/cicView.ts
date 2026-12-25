import {
  clearEl,
  downloadRelease,
  ejectUsbDrive,
  el,
  fetchReleases,
  formatBytes,
  formatError,
  listUsbDrives,
  openExternalUrl,
  pickFile,
  prepareCicUsb,
  readCicUsbLogs,
  type CicStickReport,
  type OperationResult,
  type PackageCatalogItem,
  type ReleaseChannel,
  type ReleaseInfo,
  type UsbDrive,
} from "../api";
import { t } from "../i18n";

export interface CicViewState {
  selectedPackageId: string;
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

  certPath: string | null;
  keyPath: string | null;

  usbDrives: UsbDrive[];
  usbLoading: boolean;
  usbLoadedOnce: boolean;
  selectedUsbMount: string | null;
  usbEjecting: boolean;
  uninstallMode: boolean;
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
    selectedPackageId: "cic_aa",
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

    certPath: null,
    keyPath: null,

    usbDrives: [],
    usbLoading: false,
    usbLoadedOnce: false,
    selectedUsbMount: null,
    usbEjecting: false,
    uninstallMode: false,
    riskAccepted: false,

    preparing: false,
    opResult: null,
    opError: null,

    readingLogs: false,
    cicLogsReport: null,
    cicLogsError: null,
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

function formatCicReportText(report: CicStickReport): string {
  const parts: string[] = [];
  if (typeof report.summary === "string" && report.summary.trim()) {
    parts.push(report.summary.trim());
  }
  if (Array.isArray(report.files) && report.files.length > 0) {
    for (const f of report.files) {
      const header = f.filename || f.name || f.path || "log";
      parts.push(`=== ${header} ===\n${f.content ?? ""}`);
    }
  }
  if (Array.isArray(report.logs) && report.logs.length > 0) {
    for (const item of report.logs) {
      if (typeof item === "string") {
        parts.push(item);
      } else if (item && typeof item === "object") {
        const header = item.filename || item.name || item.path || "log";
        parts.push(`=== ${header} ===\n${item.content ?? ""}`);
      }
    }
  }
  if (typeof report.raw_text === "string" && report.raw_text.trim()) {
    parts.push(report.raw_text.trim());
  }
  if (parts.length > 0) {
    return parts.join("\n\n");
  }
  return JSON.stringify(report, null, 2);
}

export function renderCicView(
  container: HTMLElement,
  state: CicViewState,
  catalog: PackageCatalogItem[],
  rerender: () => void
): void {
  clearEl(container);

  const cicPackages = catalog.filter((p) => p.unit === "cic");
  if (
    cicPackages.length > 0 &&
    !cicPackages.some((p) => p.id === state.selectedPackageId)
  ) {
    state.selectedPackageId = cicPackages[0].id;
  }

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

  const loadDrives = async (): Promise<void> => {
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

  if (!state.usbLoadedOnce && !state.usbLoading) {
    state.usbLoadedOnce = true;
    void loadDrives();
  }

  const root = el("div", { className: "view-container" });

  // Header
  root.appendChild(
    el("div", { className: "view-header" }, [
      el("div", { className: "view-title-group" }, [
        el("h1", { text: t("cicTitle") }),
        el("p", { text: t("cicDesc") }),
      ]),
      el("span", { className: "badge badge-warn", text: t("badgeUntested") }),
    ])
  );

  // Car safety banner
  root.appendChild(
    el("div", { className: "banner banner-warn" }, [
      el("div", { className: "banner-title", text: t("safetyTitle") }),
      el("div", { text: t("safetyBody") }),
    ])
  );

  // =========================================================================
  // STEP 1: Package & Release Selection
  // =========================================================================
  const step1 = el("section", { className: "card" });
  const refreshRelBtn = el("button", {
    className: "btn btn-sm",
    text: state.loadingReleases
      ? t("loadingReleases")
      : t("refreshReleasesBtn"),
    attrs: { type: "button" },
  });
  refreshRelBtn.disabled = state.loadingReleases;
  refreshRelBtn.addEventListener("click", () => void loadReleasesForCurrent());

  step1.appendChild(
    el("div", { className: "card-header" }, [
      el("h2", { className: "card-title", text: t("cicStep1Title") }),
      refreshRelBtn,
    ])
  );

  if (cicPackages.length > 0) {
    const pkgGrid = el("div", { className: "pkg-tabs" });
    for (const pkg of cicPackages) {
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
        rerender();
      });
      pkgGrid.appendChild(btn);
    }
    step1.appendChild(pkgGrid);
  }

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

  step1.appendChild(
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
    step1.appendChild(
      el("div", { className: "banner banner-info", text: t("offlineNotice") })
    );
  }
  if (state.releasesError) {
    step1.appendChild(
      el("div", { className: "banner banner-danger", text: state.releasesError })
    );
  }
  if (state.downloadMessage) {
    step1.appendChild(
      el("div", {
        className: "banner banner-success",
        text: state.downloadMessage,
      })
    );
  }
  if (state.downloadError) {
    step1.appendChild(
      el("div", {
        className: "banner banner-danger",
        text: state.downloadError,
      })
    );
  }

  const selectedRelease =
    state.releases.find((r) => r.tag_name === state.selectedReleaseTag) ?? null;

  if (state.loadingReleases) {
    step1.appendChild(
      el("div", { className: "field-hint", text: t("loadingReleases") })
    );
  } else if (state.releases.length === 0) {
    step1.appendChild(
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
        text: `${rel.asset.name} • ${formatBytes(rel.asset.size)}`,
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
    step1.appendChild(relList);
  }

  if (selectedRelease) {
    step1.appendChild(
      el("div", { className: "kv-grid" }, [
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
      ])
    );

    step1.appendChild(
      el("div", { className: "field" }, [
        el("label", { text: t("releaseNotesTitle") }),
        el("div", {
          className: "notes-box",
          text: selectedRelease.notes.trim() || t("noReleaseNotes"),
        }),
      ])
    );
  }

  root.appendChild(step1);

  // =========================================================================
  // STEP 2: Certificate & Key Files
  // =========================================================================
  const step2 = el("section", { className: "card" });
  step2.appendChild(
    el("div", { className: "card-header" }, [
      el("h2", { className: "card-title", text: t("cicStep2Title") }),
    ])
  );

  step2.appendChild(
    el("div", {
      className: "banner banner-info",
      text:
        state.selectedPackageId === "cic_carplay"
          ? t("cicCertCpNote")
          : t("cicCertAaNote"),
    })
  );

  const mkFilePickerField = (
    label: string,
    currentVal: string | null,
    extensions: string[],
    onPick: (val: string | null) => void
  ): HTMLElement => {
    const browseBtn = el("button", {
      className: "btn",
      text: t("browseBtn"),
      attrs: { type: "button" },
    });
    browseBtn.addEventListener("click", async () => {
      const picked = await pickFile(label, [{ name: label, extensions }]);
      if (picked) {
        onPick(picked);
        rerender();
      }
    });

    const clearBtn = el("button", {
      className: "btn btn-sm",
      text: t("clearBtn"),
      attrs: { type: "button" },
    });
    clearBtn.disabled = !currentVal;
    clearBtn.addEventListener("click", () => {
      onPick(null);
      rerender();
    });

    return el("div", { className: "field" }, [
      el("label", { text: label }),
      el("div", { className: "input-row" }, [
        el("input", {
          className: "input input-mono",
          attrs: {
            type: "text",
            readonly: "true",
            value: currentVal ?? "",
            placeholder: t("notSelected"),
          },
        }),
        browseBtn,
        clearBtn,
      ]),
    ]);
  };

  step2.appendChild(
    mkFilePickerField(
      t("certPathLabel"),
      state.certPath,
      ["pem", "crt", "cer", "der", "bin"],
      (v) => {
        state.certPath = v;
      }
    )
  );
  step2.appendChild(
    mkFilePickerField(
      t("keyPathLabel"),
      state.keyPath,
      ["pem", "key", "der", "bin"],
      (v) => {
        state.keyPath = v;
      }
    )
  );

  root.appendChild(step2);

  // =========================================================================
  // STEP 3: Prepare USB Stick
  // =========================================================================
  const step3 = el("section", { className: "card" });
  const refreshUsbBtn = el("button", {
    className: "btn btn-sm",
    text: state.usbLoading ? t("usbScanning") : t("usbRefreshBtn"),
    attrs: { type: "button" },
  });
  refreshUsbBtn.disabled = state.usbLoading;
  refreshUsbBtn.addEventListener("click", () => void loadDrives());

  step3.appendChild(
    el("div", { className: "card-header" }, [
      el("h2", { className: "card-title", text: t("cicStep3Title") }),
      refreshUsbBtn,
    ])
  );

  if (state.usbDrives.length === 0) {
    step3.appendChild(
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
          await loadDrives();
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
    step3.appendChild(usbList);
  }

  const selectedDrive = state.usbDrives.find(
    (d) => d.mount_point === state.selectedUsbMount
  );
  if (selectedDrive && !selectedDrive.is_fat32) {
    step3.appendChild(
      el("div", { className: "banner banner-danger", text: t("usbFat32Warn") })
    );
  }

  // Install vs Uninstall mode
  const installRadio = el("input", {
    attrs: { type: "radio", name: "cic-mode", value: "install" },
  });
  installRadio.checked = !state.uninstallMode;
  installRadio.addEventListener("change", () => {
    state.uninstallMode = false;
    rerender();
  });

  const uninstallRadio = el("input", {
    attrs: { type: "radio", name: "cic-mode", value: "uninstall" },
  });
  uninstallRadio.checked = state.uninstallMode;
  uninstallRadio.addEventListener("change", () => {
    state.uninstallMode = true;
    rerender();
  });

  step3.appendChild(
    el("div", { className: "field" }, [
      el("label", { text: t("cicModeLabel") }),
      el("div", { className: "checkbox-row" }, [
        el("label", { className: "checkbox-label" }, [
          installRadio,
          t("cicModeInstall"),
        ]),
        el("label", { className: "checkbox-label" }, [
          uninstallRadio,
          t("cicModeUninstall"),
        ]),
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
        state.certPath,
        state.keyPath,
        state.uninstallMode
      );
    } catch (err) {
      state.opError = formatError(err);
    } finally {
      state.preparing = false;
      rerender();
    }
  });
  step3.appendChild(el("div", { className: "btn-row" }, [prepareBtn]));

  if (state.opError) {
    step3.appendChild(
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
    step3.appendChild(banner);
  }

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
      el("div", { className: "banner banner-danger", text: state.cicLogsError })
    );
  }

  if (state.cicLogsReport) {
    const reportText = formatCicReportText(state.cicLogsReport);
    step4.appendChild(
      el("div", {
        className: "notes-box",
        text: reportText.trim() || t("cicNoLogs"),
      })
    );
  }

  root.appendChild(step4);
  container.appendChild(root);
}
