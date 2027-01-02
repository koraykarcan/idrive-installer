import { clearEl, el, type PackageCatalogItem } from "../api";
import { unitAuthors } from "../credits";
import { getLang, setLang, t } from "../i18n";

export type NavTab =
  | "identify"
  | "guide"
  | "entrynav2"
  | "nbt"
  | "nbtevo"
  | "nbtevo_id4"
  | "cic"
  | "ssh_open"
  | "extra_apps"
  | "logs"
  | "about";

export type ThemeMode = "light" | "dark";

export interface SidebarProps {
  activeTab: NavTab;
  theme: ThemeMode;
  logCount: number;
  catalog: PackageCatalogItem[];
  onSelectTab: (tab: NavTab) => void;
  onToggleTheme: () => void;
}

interface NavItemDef {
  id: NavTab;
  labelKey:
    | "navIdentify"
    | "navGuide"
    | "navEntrynav2"
    | "navNbt"
    | "navNbtevo"
    | "navNbtevoId4"
    | "navCic"
    | "navSshOpen"
    | "navExtraApps"
    | "navLogs"
    | "navAbout";
  badgeText?: () => string;
  badgeClass?: string;
}

let logCountBadgeEl: HTMLSpanElement | null = null;

export function updateSidebarLogCount(count: number): void {
  if (!logCountBadgeEl) return;
  if (count > 0) {
    logCountBadgeEl.textContent = String(count);
    logCountBadgeEl.style.display = "";
  } else {
    logCountBadgeEl.textContent = "";
    logCountBadgeEl.style.display = "none";
  }
}

export function renderSidebar(container: HTMLElement, props: SidebarProps): void {
  clearEl(container);
  logCountBadgeEl = null;

  const brand = el("div", { className: "sidebar-brand" }, [
    el("h2", { className: "sidebar-brand-title", text: t("appTitle") }),
    el("p", { className: "sidebar-brand-sub", text: t("appSubtitle") }),
  ]);

  const unitItems: NavItemDef[] = [
    { id: "identify", labelKey: "navIdentify" },
    { id: "guide", labelKey: "navGuide" },
    {
      id: "entrynav2",
      labelKey: "navEntrynav2",
      badgeText: () => t("badgeBeta"),
      badgeClass: "badge badge-beta",
    },
    {
      id: "nbt",
      labelKey: "navNbt",
      badgeText: () => t("badgeBeta"),
      badgeClass: "badge badge-beta",
    },
    {
      id: "nbtevo",
      labelKey: "navNbtevo",
      badgeText: () => t("badgeBeta"),
      badgeClass: "badge badge-beta",
    },
    {
      id: "nbtevo_id4",
      labelKey: "navNbtevoId4",
      badgeText: () => t("badgeBeta"),
      badgeClass: "badge badge-beta",
    },
    {
      id: "cic",
      labelKey: "navCic",
      badgeText: () => t("badgeBeta"),
      badgeClass: "badge badge-beta",
    },
  ];

  const toolItems: NavItemDef[] = [
    { id: "ssh_open", labelKey: "navSshOpen" },
    { id: "extra_apps", labelKey: "navExtraApps" },
    {
      id: "logs",
      labelKey: "navLogs",
      badgeClass: "badge badge-neutral",
    },
    { id: "about", labelKey: "navAbout" },
  ];

  const buildNav = (items: NavItemDef[]): HTMLElement => {
    const nav = el("nav", { className: "sidebar-nav" });
    for (const item of items) {
      const btn = el("button", {
        className: `nav-item${props.activeTab === item.id ? " active" : ""}`,
        attrs: {
          type: "button",
          "aria-current": props.activeTab === item.id ? "page" : "false",
        },
      });

      const label = el("span", {
        className: "nav-item-label",
        text: t(item.labelKey),
      });
      // Tool tabs match no catalog unit, so they get no authors.
      const authors = unitAuthors(
        props.catalog,
        item.id as PackageCatalogItem["unit"]
      ).join(", ");
      if (authors) {
        btn.title = authors;
        btn.appendChild(
          el("span", { className: "nav-item-text" }, [
            label,
            el("span", { className: "nav-item-authors", text: authors }),
          ])
        );
      } else {
        btn.appendChild(label);
      }

      if (item.id === "logs") {
        const badge = el("span", {
          className: item.badgeClass ?? "badge badge-neutral",
          text: props.logCount > 0 ? String(props.logCount) : "",
        });
        if (props.logCount <= 0) {
          badge.style.display = "none";
        }
        logCountBadgeEl = badge;
        btn.appendChild(badge);
      } else if (item.badgeText) {
        btn.appendChild(
          el("span", {
            className: item.badgeClass ?? "badge badge-neutral",
            text: item.badgeText(),
          })
        );
      }

      btn.addEventListener("click", () => props.onSelectTab(item.id));
      nav.appendChild(btn);
    }
    return nav;
  };

  // Language segmented control
  const lang = getLang();
  const trBtn = el("button", {
    className: lang === "tr" ? "active" : "",
    text: "TR",
    attrs: { type: "button", "aria-pressed": String(lang === "tr") },
  });
  trBtn.addEventListener("click", () => setLang("tr"));

  const enBtn = el("button", {
    className: lang === "en" ? "active" : "",
    text: "EN",
    attrs: { type: "button", "aria-pressed": String(lang === "en") },
  });
  enBtn.addEventListener("click", () => setLang("en"));

  const deBtn = el("button", {
    className: lang === "de" ? "active" : "",
    text: "DE",
    attrs: { type: "button", "aria-pressed": String(lang === "de") },
  });
  deBtn.addEventListener("click", () => setLang("de"));

  const langSeg = el("div", { className: "segmented", attrs: { role: "group", "aria-label": t("langLabel") } }, [
    trBtn,
    enBtn,
    deBtn,
  ]);

  const themeBtn = el("button", {
    className: "btn btn-sm",
    text: props.theme === "dark" ? t("themeLight") : t("themeDark"),
    attrs: { type: "button", "aria-label": t("themeToggleAria") },
  });
  themeBtn.addEventListener("click", props.onToggleTheme);

  const footer = el("div", { className: "sidebar-footer" }, [
    el("div", { className: "sidebar-controls-row" }, [
      el("span", { className: "field-hint", text: t("langLabel") }),
      langSeg,
    ]),
    themeBtn,
  ]);

  container.appendChild(brand);
  container.appendChild(
    el("div", { className: "sidebar-section-label", text: t("navUnits") })
  );
  container.appendChild(buildNav(unitItems));
  container.appendChild(
    el("div", { className: "sidebar-section-label", text: t("navTools") })
  );
  container.appendChild(buildNav(toolItems));
  container.appendChild(footer);
}
