import {
  checkForAppUpdate,
  clearEl,
  el,
  formatError,
  installAppUpdate,
  openExternalUrl,
  relaunchApp,
  type AppInfo,
  type AppUpdateInfo,
} from "../api";
import { backendText } from "../backendText";
import { t } from "../i18n";

export interface AboutViewState {
  checking: boolean;
  installing: boolean;
  update: AppUpdateInfo | null;
  upToDate: boolean;
  installedReadyToRelaunch: boolean;
  error: string | null;
}

export function createAboutViewState(): AboutViewState {
  return {
    checking: false,
    installing: false,
    update: null,
    upToDate: false,
    installedReadyToRelaunch: false,
    error: null,
  };
}

interface CreditItem {
  name: string;
  project: string;
  license: string;
  url: string;
}

const CREDITS: CreditItem[] = [
  {
    name: "Valentin Radu (valinet)",
    project: "valinet/nbt-aacp — NBT CarPlay & Android Auto",
    license: "PolyForm NC 1.0.0 / GPL-3.0",
    url: "https://github.com/valinet/nbt-aacp",
  },
  {
    name: "JayJay3071",
    project: "JayJay3071/nbt-android-auto — NBT CarPlay & AA",
    license: "PolyForm NC 1.0.0 / GPL-3.0",
    url: "https://github.com/JayJay3071/nbt-android-auto",
  },
  {
    name: "Oğuz Karcan (oguzkarcan)",
    project: "oguzkarcan/EntryNav2-CarPlay — EntryNav2 Apple CarPlay",
    license: "GPL-3.0-or-later, parts PolyForm Noncommercial 1.0.0",
    url: "https://github.com/oguzkarcan/EntryNav2-CarPlay",
  },
  {
    name: "Jiraiya43",
    project: "Jiraiya43/EntryNav2-Android-Auto — EntryNav2 Android Auto",
    license: "PolyForm Noncommercial 1.0.0",
    url: "https://github.com/Jiraiya43/EntryNav2-Android-Auto",
  },
  {
    name: "st1ng",
    project: "st1ng/nbtevo-carplay-advanced — NBT EVO CarPlay Advanced Settings",
    license: "PolyForm Noncommercial 1.0.0",
    url: "https://github.com/st1ng/nbtevo-carplay-advanced",
  },
  {
    name: "nanaisu / Sq00ky",
    project: "Sq00ky/Supra-iDrive6-Android-Auto — NBT-AAD",
    license: "PolyForm Noncommercial 1.0.0",
    url: "https://github.com/Sq00ky/Supra-iDrive6-Android-Auto",
  },
  {
    name: "Kordoff @ Cars Done",
    project: "cars-done/NBT-EVO-ID4-AACP — NBT EVO iDrive 4 CarPlay & Android Auto",
    license: "PolyForm Noncommercial 1.0.0, parts GPL-3.0-only",
    url: "https://github.com/cars-done/NBT-EVO-ID4-AACP",
  },
  {
    name: "josemalm32",
    project: "josemalm32/bmw-cic-androidauto — CIC HIGH AAPlugin",
    license: "PolyForm Noncommercial 1.0.0",
    url: "https://github.com/josemalm32/bmw-cic-androidauto",
  },
  {
    name: "bmw-cic-mmi contributors",
    project: "wdijahah/bmw-cic-mmi — CIC HIGH CPPlugin",
    license: "No license for the whole project; parts GPL-3.0 and PolyForm Noncommercial 1.0.0",
    url: "https://github.com/wdijahah/bmw-cic-mmi",
  },
  {
    name: "kdrcoding",
    project: "Community research & tooling contributions",
    license: "GPL-3.0",
    url: "https://github.com/kdrcoding",
  },
  {
    name: "Bavarian SSH Client",
    project: "Temporary NBT EVO SSH unlock client (SHA-256 verified)",
    license: "Freeware, non-commercial",
    url: "https://ssh.bavarian-aa.uk/",
  },
  {
    name: "Xayanix",
    project: "NBT-Evo SSH Unlocker (007.xxx SVK-gated permanent + revert)",
    license: "No license stated",
    url: "https://github.com/Xayanix",
  },
  {
    name: "iDriveDeck (inotbarnacle)",
    project: "inotbarnacle/iDriveDeck — extra menus for NBT EVO iDrive 6 and EntryNav2, opened as its own installer",
    license: "Own parts up to 0.8.1 MIT, later ones all rights reserved (official builds for personal use); CarPlayDeck PolyForm Noncommercial 1.0.0",
    url: "https://github.com/inotbarnacle/iDriveDeck",
  },
];

export function renderAboutView(
  container: HTMLElement,
  appInfo: AppInfo | null,
  state: AboutViewState,
  rerender: () => void
): void {
  clearEl(container);

  const root = el("div", { className: "view-container" });

  root.appendChild(
    el("div", { className: "view-header" }, [
      el("div", { className: "view-title-group" }, [
        el("h1", { text: t("aboutTitle") }),
        el("p", { text: t("aboutDesc") }),
      ]),
    ])
  );

  // App Info Card
  const infoCard = el("section", { className: "card" });
  const repoUrl = `https://github.com/${appInfo?.repo ?? "koraykarcan/idrive-installer"}`;

  const openRepoBtn = el("button", {
    className: "btn btn-sm",
    text: t("aboutOpenRepo"),
    attrs: { type: "button" },
  });
  openRepoBtn.addEventListener("click", () => {
    void openExternalUrl(repoUrl);
  });

  infoCard.appendChild(
    el("div", { className: "card-header" }, [
      el("h2", { className: "card-title", text: t("aboutInfoTitle") }),
      openRepoBtn,
    ])
  );

  const kv = el("div", { className: "kv-grid" }, [
    el("div", { className: "kv-item" }, [
      el("span", { className: "kv-label", text: t("aboutVersion") }),
      el("span", {
        className: "kv-value mono",
        text: appInfo?.version ?? "—",
      }),
    ]),
    el("div", { className: "kv-item" }, [
      el("span", { className: "kv-label", text: t("aboutPlatform") }),
      el("span", {
        className: "kv-value mono",
        text: appInfo ? `${appInfo.os} / ${appInfo.arch}` : "—",
      }),
    ]),
    el("div", { className: "kv-item" }, [
      el("span", { className: "kv-label", text: t("aboutRepo") }),
      el("span", {
        className: "kv-value mono",
        text: appInfo?.repo ?? "koraykarcan/idrive-installer",
      }),
    ]),
    el("div", { className: "kv-item" }, [
      el("span", { className: "kv-label", text: t("aboutLogFile") }),
      el("span", {
        className: "kv-value mono",
        text: appInfo?.log_file ?? "—",
      }),
    ]),
    el("div", { className: "kv-item field-full" }, [
      el("span", { className: "kv-label", text: t("aboutCacheDir") }),
      el("span", {
        className: "kv-value mono",
        text: appInfo?.cache_dir ?? "—",
      }),
    ]),
  ]);
  infoCard.appendChild(kv);
  root.appendChild(infoCard);

  // Self-Updater Card
  const updaterCard = el("section", { className: "card" });
  updaterCard.appendChild(
    el("div", { className: "card-header" }, [
      el("div", {}, [
        el("h2", { className: "card-title", text: t("updaterTitle") }),
        el("p", { className: "card-subtitle", text: t("updaterDesc") }),
      ]),
    ])
  );

  const updaterActions = el("div", { className: "btn-row" });

  const checkBtn = el("button", {
    className: "btn btn-primary",
    text: state.checking ? t("updaterChecking") : t("updaterCheckBtn"),
    attrs: { type: "button" },
  });
  checkBtn.disabled = state.checking || state.installing;
  checkBtn.addEventListener("click", async () => {
    state.checking = true;
    state.error = null;
    state.upToDate = false;
    state.update = null;
    rerender();
    try {
      const result = await checkForAppUpdate();
      if (result) {
        state.update = result;
      } else {
        state.upToDate = true;
      }
    } catch (err) {
      state.error = `${t("updaterUnavailable")} (${backendText(formatError(err))})`;
    } finally {
      state.checking = false;
      rerender();
    }
  });
  updaterActions.appendChild(checkBtn);

  if (state.update && !state.installedReadyToRelaunch) {
    const installBtn = el("button", {
      className: "btn",
      text: state.installing
        ? t("updaterInstalling")
        : t("updaterDownloadInstallBtn"),
      attrs: { type: "button" },
    });
    installBtn.disabled = state.installing;
    installBtn.addEventListener("click", async () => {
      if (!state.update) return;
      state.installing = true;
      state.error = null;
      rerender();
      try {
        await installAppUpdate();
        state.installedReadyToRelaunch = true;
      } catch (err) {
        state.error = backendText(formatError(err));
      } finally {
        state.installing = false;
        rerender();
      }
    });
    updaterActions.appendChild(installBtn);
  }

  if (state.installedReadyToRelaunch) {
    const relaunchBtn = el("button", {
      className: "btn btn-primary",
      text: t("updaterRelaunchBtn"),
      attrs: { type: "button" },
    });
    relaunchBtn.addEventListener("click", async () => {
      try {
        await relaunchApp();
      } catch (err) {
        state.error = `${t("updaterRelaunchFailed")} (${backendText(formatError(err))})`;
        rerender();
      }
    });
    updaterActions.appendChild(relaunchBtn);
  }

  updaterCard.appendChild(updaterActions);

  if (state.upToDate) {
    updaterCard.appendChild(
      el("div", { className: "banner banner-success", text: t("updaterUpToDate") })
    );
  }

  if (state.update && !state.installedReadyToRelaunch) {
    const banner = el("div", { className: "banner banner-info" }, [
      el("div", {
        className: "banner-title",
        text: `${t("updaterAvailable")} v${state.update.version}`,
      }),
    ]);
    if (state.update.notes) {
      banner.appendChild(
        el("div", { className: "notes-box", text: state.update.notes })
      );
    }
    updaterCard.appendChild(banner);
  }

  if (state.installedReadyToRelaunch) {
    updaterCard.appendChild(
      el("div", {
        className: "banner banner-success",
        text: t("updaterReadyRelaunch"),
      })
    );
  }

  if (state.error) {
    updaterCard.appendChild(
      el("div", { className: "banner banner-warn", text: state.error })
    );
  }

  root.appendChild(updaterCard);

  // Credits Card
  const creditsCard = el("section", { className: "card" });
  creditsCard.appendChild(
    el("div", { className: "card-header" }, [
      el("h2", { className: "card-title", text: t("creditsTitle") }),
    ])
  );
  creditsCard.appendChild(
    el("p", { className: "card-subtitle", text: t("creditsIntro") })
  );

  const grid = el("div", { className: "credits-list" });
  for (const item of CREDITS) {
    const card = el("div", { className: "credit-card" }, [
      el("div", { className: "credit-name", text: item.name }),
      el("div", { className: "credit-role", text: item.project }),
      el("div", { className: "list-row-meta", text: backendText(item.license) }),
    ]);
    const linkBtn = el("button", {
      className: "btn btn-sm",
      text: t(item.url.startsWith("https://github.com/") ? "openOnGithub" : "openWebsite"),
      attrs: { type: "button", style: "align-self: flex-start; margin-top: 4px;" },
    });
    linkBtn.addEventListener("click", () => {
      void openExternalUrl(item.url);
    });
    card.appendChild(linkBtn);
    grid.appendChild(card);
  }
  creditsCard.appendChild(grid);

  creditsCard.appendChild(
    el("div", { className: "banner banner-info", text: t("disclaimerText") })
  );

  root.appendChild(creditsCard);
  container.appendChild(root);
}
