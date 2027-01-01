import {
  clearEl,
  el,
  formatError,
  getIdriveDeckState,
  openExternalUrl,
  openIdriveDeck,
  type AppInfo,
  type OperationResult,
} from "../api";
import { renderOperationBanner } from "../components/banners";
import { t, type TranslationKey } from "../i18n";

const PROJECT_URL = "https://github.com/inotbarnacle/iDriveDeck";

export interface ExtraAppsViewState {
  confirmed: boolean;
  running: boolean;
  result: OperationResult | null;
  error: string | null;
  /** This page waits for the end of the open installer. */
  watching: boolean;
  /** The installer did not end with Quit. */
  lost: boolean;
}

export function createExtraAppsViewState(): ExtraAppsViewState {
  return { confirmed: false, running: false, result: null, error: null, watching: false, lost: false };
}

function linkButton(key: TranslationKey, url: string): HTMLButtonElement {
  const button = el("button", { className: "btn", text: t(key), attrs: { type: "button" } });
  button.addEventListener("click", () => {
    void openExternalUrl(url);
  });
  return button;
}

function list(tag: "ul" | "ol", keys: readonly TranslationKey[]): HTMLElement {
  return el(tag, { className: "plain-list guide-list" }, keys.map((key) => el("li", { text: t(key) })));
}

/** Programs of other people for the head unit. This app opens their own installer and installs nothing of them. */
export function renderExtraAppsView(
  container: HTMLElement,
  /** Null until the Rust side has answered. */
  appInfo: AppInfo | null,
  state: ExtraAppsViewState,
  rerender: () => void
): void {
  clearEl(container);

  const root = el("div", { className: "view-container" });
  root.appendChild(
    el("div", { className: "view-header" }, [
      el("div", { className: "view-title-group" }, [
        el("h1", { text: t("extraTitle") }),
        el("p", { text: t("extraDesc") }),
      ]),
    ])
  );

  const card = el("section", { className: "card" }, [
    el("div", { className: "card-header" }, [
      el("div", {}, [
        el("h2", { className: "card-title", text: "iDriveDeck" }),
        el("p", { className: "card-subtitle", text: t("deckWhat") }),
      ]),
    ]),
    el("div", { className: "banner banner-info", text: t("deckUnits") }),
    el("div", { className: "banner banner-warn" }, [
      el("div", { className: "banner-title", text: t("deckWarnTitle") }),
      list("ul", [
        "deckWarnOthers",
        "deckWarnUnit",
        "deckWarnDriving",
        "deckWarnCarPlay",
        "deckWarnTogether",
        "deckWarnLost",
        "deckWarnRemove",
      ]),
    ]),
  ]);

  if (appInfo?.os === "linux") {
    card.appendChild(el("div", { className: "banner banner-info", text: t("deckLinux") }));
    card.appendChild(
      el("div", { className: "btn-row" }, [linkButton("deckReleasesBtn", `${PROJECT_URL}/releases`)])
    );
  } else {
    card.appendChild(el("h3", { text: t("deckStepsTitle") }));
    card.appendChild(list("ol", ["deckStep1", "deckStep2", "deckStep3", "deckStep4", "deckStep5"]));
    appendOpener(card, appInfo, state, rerender);
  }

  card.appendChild(el("div", { className: "field-hint", text: t("deckRecoveryHint") }));
  card.appendChild(
    el("div", { className: "btn-row" }, [
      linkButton("deckProjectBtn", PROJECT_URL),
      linkButton("deckRecoveryBtn", `${PROJECT_URL}/releases/tag/installer-v0.7.22`),
    ])
  );
  root.appendChild(card);
  container.appendChild(root);
}

/** Takes back that the installer is open once it has ended, and the request to wait once that is over. */
async function watchInstaller(state: ExtraAppsViewState, rerender: () => void): Promise<void> {
  if (state.watching) return;
  state.watching = true;
  let now = "open";
  do {
    await new Promise((resolve) => setTimeout(resolve, 2000));
    const before = now;
    now = await getIdriveDeckState().catch(() => before);
    if (now === before) continue;
    if (now !== "open") state.result = null;
    state.lost = now === "lost";
    rerender();
  } while (now === "open" || now === "lost");
  state.watching = false;
}

function appendOpener(
  card: HTMLElement,
  appInfo: AppInfo | null,
  state: ExtraAppsViewState,
  rerender: () => void
): void {
  const confirm = el("input", { attrs: { type: "checkbox" } });
  confirm.checked = state.confirmed;
  confirm.disabled = state.running;
  confirm.addEventListener("change", () => {
    state.confirmed = confirm.checked;
    rerender();
  });
  card.appendChild(
    el("div", { className: "banner banner-warn" }, [
      el("label", { className: "checkbox-label" }, [confirm, t("deckConfirm")]),
    ])
  );

  const open = el("button", {
    className: "btn btn-primary",
    text: state.running ? t("deckOpening") : t("deckOpenBtn"),
    attrs: { type: "button" },
  });
  open.disabled = state.running || !state.confirmed || !appInfo;
  open.addEventListener("click", async () => {
    if (state.running || !state.confirmed) return;
    state.running = true;
    state.result = null;
    state.error = null;
    rerender();
    try {
      state.result = await openIdriveDeck();
      void watchInstaller(state, rerender);
    } catch (err) {
      state.error = formatError(err);
    } finally {
      state.running = false;
      rerender();
    }
  });
  card.appendChild(el("div", { className: "btn-row" }, [open]));
  card.appendChild(el("div", { className: "field-hint", text: t("deckChecked") }));
  const banner = renderOperationBanner(state.result, state.error);
  if (banner) card.appendChild(banner);
  if (state.lost) card.appendChild(el("div", { className: "banner banner-danger", text: t("deckLost") }));
}

/** The way to the page from the page of a unit that iDriveDeck is made for. */
export function renderExtraAppsCard(onOpen: () => void): HTMLElement {
  const button = el("button", { className: "btn", text: t("deckCardBtn"), attrs: { type: "button" } });
  button.addEventListener("click", onOpen);
  return el("section", { className: "card" }, [
    el("div", { className: "card-header" }, [
      el("div", {}, [
        el("h2", { className: "card-title", text: `${t("navExtraApps")}: iDriveDeck` }),
        el("p", { className: "card-subtitle", text: t("deckCardDesc") }),
      ]),
    ]),
    el("div", { className: "btn-row" }, [button]),
  ]);
}
