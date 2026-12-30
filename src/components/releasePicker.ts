import { featureChoice, packagesLike } from "../packageChoice";
import {
  downloadRelease,
  el,
  fetchReleases,
  formatBytes,
  formatError,
  openExternalUrl,
  type PackageCatalogItem,
  type ReleaseChannel,
  type ReleaseInfo,
} from "../api";
import { backendText } from "../backendText";
import { t } from "../i18n";

export interface ReleasePickerState {
  selectedPackageId: string;
  includeStable: boolean;
  includeBeta: boolean;
  includePrerelease: boolean;
  /**
   * Who last set the pre-release box for this package. The app ticks it when the recommended release
   * is one, but never against the user's choice.
   */
  prereleaseSetBy: "app" | "user" | null;
  loadingReleases: boolean;
  releasesLoadedForPkg: string | null;
  releasesOffline: boolean;
  releases: ReleaseInfo[];
  releasesError: string | null;
  selectedReleaseTag: string | null;
  downloadingTag: string | null;
  downloadMessage: string | null;
  downloadError: string | null;
}

export function createReleasePickerState(
  defaultPackageId: string
): ReleasePickerState {
  return {
    selectedPackageId: defaultPackageId,
    includeStable: true,
    includeBeta: true,
    includePrerelease: false,
    prereleaseSetBy: null,
    loadingReleases: false,
    releasesLoadedForPkg: null,
    releasesOffline: false,
    releases: [],
    releasesError: null,
    selectedReleaseTag: null,
    downloadingTag: null,
    downloadMessage: null,
    downloadError: null,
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

export function filterReleasesByChannel(
  state: ReleasePickerState
): ReleaseInfo[] {
  return state.releases.filter((rel) => {
    if (rel.channel === "stable") return state.includeStable;
    if (rel.channel === "beta") return state.includeBeta;
    return state.includePrerelease;
  });
}

function ensureValidSelectedTag(state: ReleasePickerState): ReleaseInfo | null {
  const visible = filterReleasesByChannel(state);
  const current = visible.find((r) => r.tag_name === state.selectedReleaseTag);
  if (current) return current;
  const next = visible.find((r) => r.recommended) ?? visible[0] ?? null;
  state.selectedReleaseTag = next?.tag_name ?? null;
  return next;
}

/** Some projects publish only pre-releases; without this their list looks empty. */
function showRecommendedChannel(state: ReleasePickerState): void {
  const recommended = state.releases.find((r) => r.recommended);
  if (
    recommended?.channel === "prerelease" &&
    !state.includePrerelease &&
    state.prereleaseSetBy !== "user"
  ) {
    state.includePrerelease = true;
    state.prereleaseSetBy = "app";
  }
}

export async function loadReleasesForState(
  state: ReleasePickerState,
  opts: { forceRefresh?: boolean; rerender: () => void }
): Promise<void> {
  const reqPkgId = state.selectedPackageId;
  if (!reqPkgId) return;

  state.loadingReleases = true;
  state.releasesError = null;
  state.downloadMessage = null;
  state.downloadError = null;
  opts.rerender();

  try {
    const resp = await fetchReleases(reqPkgId, Boolean(opts.forceRefresh));
    // Guard against stale async responses if user switched packages mid-flight
    if (reqPkgId !== state.selectedPackageId) return;

    state.releases = resp.releases;
    state.releasesOffline = resp.offline;
    state.releasesLoadedForPkg = reqPkgId;
    showRecommendedChannel(state);
    ensureValidSelectedTag(state);
  } catch (err) {
    if (reqPkgId !== state.selectedPackageId) return;
    state.releasesError = formatError(err);
  } finally {
    if (reqPkgId === state.selectedPackageId) {
      state.loadingReleases = false;
      opts.rerender();
    }
  }
}

export interface ReleasePickerRenderOptions {
  title: string;
  packages: PackageCatalogItem[];
  showPublishedDate?: boolean;
  onPackageSelected?: (pkg: PackageCatalogItem) => void;
  extraControlsAfterPackages?: () => HTMLElement | null;
  rerender: () => void;
}

export function renderReleasePickerCard(
  state: ReleasePickerState,
  opts: ReleasePickerRenderOptions
): { card: HTMLElement; selectedRelease: ReleaseInfo | null } {
  const card = el("section", { className: "card" });

  const refreshRelBtn = el("button", {
    className: "btn btn-sm",
    text: state.loadingReleases
      ? t("loadingReleases")
      : t("refreshReleasesBtn"),
    attrs: { type: "button" },
  });
  refreshRelBtn.disabled = state.loadingReleases;
  refreshRelBtn.addEventListener(
    "click",
    () => void loadReleasesForState(state, { forceRefresh: true, rerender: opts.rerender })
  );

  card.appendChild(
    el("div", { className: "card-header" }, [
      el("h2", { className: "card-title", text: opts.title }),
      refreshRelBtn,
    ])
  );

  // Package selector cards
  if (opts.packages.length > 0) {
    const selectedPkg =
      opts.packages.find((p) => p.id === state.selectedPackageId) ?? null;
    const selectPackage = (pkg: PackageCatalogItem): void => {
      if (state.selectedPackageId === pkg.id) return;
      state.selectedPackageId = pkg.id;
      state.releasesLoadedForPkg = null;
      state.releases = [];
      if (state.prereleaseSetBy === "app") state.includePrerelease = false;
      state.prereleaseSetBy = null;
      state.selectedReleaseTag = null;
      state.releasesError = null;
      state.downloadMessage = null;
      state.downloadError = null;
      opts.onPackageSelected?.(pkg);
      opts.rerender();
    };
    card.appendChild(featureChoice(opts.packages, selectedPkg, selectPackage));

    const pkgGrid = el("div", { className: "pkg-tabs" });
    for (const pkg of packagesLike(opts.packages, selectedPkg)) {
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
            text: `${pkg.repo} • ${backendText(pkg.license)}`,
          }),
        ]
      );
      btn.addEventListener("click", () => selectPackage(pkg));
      pkgGrid.appendChild(btn);
    }
    card.appendChild(pkgGrid);
  }

  const extra = opts.extraControlsAfterPackages?.();
  if (extra) {
    card.appendChild(extra);
  }

  // Client-side channel filter checkboxes (zero IPC refetches)
  const mkChannelCheck = (
    label: string,
    checked: boolean,
    onChange: (val: boolean) => void
  ): HTMLElement => {
    const input = el("input", { attrs: { type: "checkbox" } });
    input.checked = checked;
    input.addEventListener("change", () => {
      onChange(input.checked);
      ensureValidSelectedTag(state);
      opts.rerender();
    });
    return el("label", { className: "checkbox-label" }, [input, label]);
  };

  card.appendChild(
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
          state.prereleaseSetBy = "user";
        }),
      ]),
    ])
  );

  if (state.releasesOffline) {
    card.appendChild(
      el("div", { className: "banner banner-info", text: t("offlineNotice") })
    );
  }
  if (state.releasesError) {
    card.appendChild(
      el("div", { className: "banner banner-danger", text: backendText(state.releasesError) })
    );
  }
  if (state.downloadMessage) {
    card.appendChild(
      el("div", {
        className: "banner banner-success",
        text: state.downloadMessage,
      })
    );
  }
  if (state.downloadError) {
    card.appendChild(
      el("div", {
        className: "banner banner-danger",
        text: backendText(state.downloadError),
      })
    );
  }

  const visibleReleases = filterReleasesByChannel(state);
  const selectedRelease = ensureValidSelectedTag(state);

  if (state.loadingReleases) {
    card.appendChild(
      el("div", { className: "field-hint", text: t("loadingReleases") })
    );
  } else if (visibleReleases.length === 0) {
    card.appendChild(
      el("div", { className: "field-hint", text: t("noReleasesFound") })
    );
  } else {
    const relList = el("div", { className: "item-list" });
    for (const rel of visibleReleases) {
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
        rel.recommended
          ? el("span", { className: "badge badge-success", text: t("badgeRecommended") })
          : null,
        rel.cached_locally
          ? el("span", {
              className: "badge badge-success",
              text: t("badgeCached"),
            })
          : null,
        rel.cached_locally && !rel.asset.sha256
          ? el("span", {
              className: "badge badge-warn",
              text: t("badgeNotVerified"),
            })
          : null,
      ]);

      const dateSuffix =
        opts.showPublishedDate && rel.published_at
          ? ` • ${rel.published_at.slice(0, 10)}`
          : "";
      const metaLine = el("div", {
        className: "list-row-meta mono",
        text: `${rel.asset.name} • ${formatBytes(rel.asset.size)}${dateSuffix}`,
      });

      const actions = el("div", { className: "btn-row" });
      const selectBtn = el("button", {
        className: isSelected ? "btn btn-sm btn-primary" : "btn btn-sm",
        text: t("useCandidate"),
        attrs: { type: "button" },
      });
      selectBtn.addEventListener("click", () => {
        state.selectedReleaseTag = rel.tag_name;
        opts.rerender();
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
        opts.rerender();
        try {
          const { verified } = await downloadRelease(rel);
          rel.cached_locally = true;
          if (state.selectedPackageId === rel.package_id) {
            state.downloadMessage = `${t(verified ? "downloadedOk" : "downloadedNotVerified")} (${rel.tag_name})`;
          }
        } catch (err) {
          if (state.selectedPackageId === rel.package_id) {
            state.downloadError = formatError(err);
          }
        } finally {
          state.downloadingTag = null;
          opts.rerender();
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
    card.appendChild(relList);
  }

  // Selected Release Details (SHA-256 + plain-text notes)
  if (selectedRelease) {
    card.appendChild(
      el("div", { className: "kv-grid" }, [
        el("div", { className: "kv-item field-full" }, [
          el("span", { className: "kv-label", text: t("releaseSha") }),
          el("span", {
            className: "kv-value mono",
            text: selectedRelease.asset.sha256 ?? t("releaseShaUnknown"),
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

    card.appendChild(
      el("div", { className: "field" }, [
        el("label", { text: t("releaseNotesTitle") }),
        el("div", {
          className: "notes-box",
          text: selectedRelease.notes.trim() || t("noReleaseNotes"),
        }),
      ])
    );
  }

  return { card, selectedRelease };
}
