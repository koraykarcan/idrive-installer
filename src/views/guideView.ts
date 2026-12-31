import { clearEl, el, openExternalUrl, type UnitFamily } from "../api";
import { GLOSSARY, GUIDES, type GuideText } from "../guide";
import { getLang, t, type TranslationKey } from "../i18n";
import { openPageLabel, unitDisplayName } from "./identifyView";

export interface GuideViewState {
  unit: UnitFamily | null;
}

export interface GuideViewProps {
  onOpenUnit: (unit: UnitFamily) => void;
  onIdentify: () => void;
}

const UNITS: readonly UnitFamily[] = ["entrynav2", "nbt", "nbtevo", "nbtevo_id4", "cic"];

const GUIDE_LANG_INDEX = { tr: 0, en: 1, de: 2 } as const;

/** Picks the language and replaces `{key}` with that button's or page's current label. */
function guideText(text: GuideText): string {
  return text[GUIDE_LANG_INDEX[getLang()]].replace(/\{(\w+)\}/g, (_, key: string) =>
    t(key as TranslationKey)
  );
}

function button(text: string, className: string, onClick: () => void): HTMLButtonElement {
  const btn = el("button", { className, text, attrs: { type: "button" } });
  btn.addEventListener("click", onClick);
  return btn;
}

/** Link to the guide, placed under the title of the pages where a first-time user may get stuck. */
export function guideLink(onOpen: () => void): HTMLButtonElement {
  return button(t("guideLink"), "link-btn", onOpen);
}

/** What NBT EVO owners must know before they install, also shown to those who skip the guide. */
export function unitWarning(unit: UnitFamily): HTMLElement | null {
  const warning = GUIDES[unit].warning;
  if (!warning) return null;
  return el("div", { className: "banner banner-danger" }, [
    el("div", { className: "banner-title", text: t("guideWarningTitle") }),
    el("div", { text: guideText(warning) }),
  ]);
}

function listCard(title: string, tag: "ol" | "ul", items: readonly GuideText[]): HTMLElement {
  return el("section", { className: "card" }, [
    el("h2", { className: "card-title", text: title }),
    el(tag, { className: "plain-list guide-list" }, items.map((item) => el("li", { text: guideText(item) }))),
  ]);
}

function termsCard(title: string, rows: ReadonlyArray<[GuideText, GuideText]>): HTMLElement {
  return el("section", { className: "card" }, [
    el("h2", { className: "card-title", text: title }),
    ...rows.map(([term, text]) =>
      el("div", {}, [
        el("div", { className: "list-row-title", text: guideText(term) }),
        el("div", { className: "guide-answer", text: guideText(text) }),
      ])
    ),
  ]);
}

export function renderGuideView(
  container: HTMLElement,
  state: GuideViewState,
  props: GuideViewProps,
  rerender: () => void
): void {
  clearEl(container);
  const root = el("div", { className: "view-container" });

  root.appendChild(
    el("div", { className: "view-header" }, [
      el("div", { className: "view-title-group" }, [
        el("h1", { text: t("guideTitle") }),
        el("p", { text: t("guideDesc") }),
      ]),
    ])
  );

  const grid = el("div", { className: "map-grid" });
  for (const unit of UNITS) {
    const active = unit === state.unit;
    const tile = el(
      "button",
      {
        className: `pkg-tab${active ? " active" : ""}`,
        attrs: { type: "button", "aria-pressed": String(active) },
      },
      [el("span", { className: "pkg-tab-name", text: unitDisplayName(unit) })]
    );
    tile.addEventListener("click", () => {
      state.unit = unit;
      rerender();
    });
    grid.appendChild(tile);
  }
  root.appendChild(
    el("section", { className: "card" }, [
      el("h2", { className: "card-title", text: t("guidePickUnit") }),
      grid,
      el("div", {}, [button(t("identifyNotSure"), "link-btn", props.onIdentify)]),
    ])
  );

  if (state.unit) {
    const unit = state.unit;
    const guide = GUIDES[unit];
    const warning = unitWarning(unit);
    if (warning) root.appendChild(warning);
    root.appendChild(listCard(t("guideNeed"), "ul", guide.need));
    for (const part of guide.parts) {
      root.appendChild(listCard(guideText(part.title), "ol", part.steps));
    }
    root.appendChild(
      termsCard(t("guideProblems"), guide.problems.map((p) => [p.problem, p.answer]))
    );

    const links = guide.links.map(({ label, url }) =>
      button(`${label} ↗`, "btn btn-sm", () => void openExternalUrl(url))
    );
    root.appendChild(
      el("section", { className: "card" }, [
        el("div", { className: "btn-row" }, [
          button(openPageLabel(unit), "btn btn-primary", () => props.onOpenUnit(unit)),
        ]),
        el("div", { className: "field-hint", text: t("guideLinksHint") }),
        el("div", { className: "btn-row" }, links),
      ])
    );
  }

  root.appendChild(termsCard(t("guideGlossary"), GLOSSARY.map((g) => [g.word, g.meaning])));
  container.appendChild(root);
}
