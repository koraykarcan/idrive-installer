import {
  el,
  openExternalUrl,
  type PackageCatalogItem,
  type UnitFamily,
} from "./api";
import { t } from "./i18n";

/** Unique developer names of a unit's packages; empty until the catalog loads. */
export function unitAuthors(
  catalog: PackageCatalogItem[],
  unit: UnitFamily
): string[] {
  const names = catalog
    .filter((p) => p.unit === unit)
    .flatMap((p) => p.author.split(/,| \/ /))
    .map((name) => name.trim())
    .filter(Boolean);
  return [...new Set(names)];
}

export function unitTitle(
  title: string,
  catalog: PackageCatalogItem[],
  unit: UnitFamily
): HTMLElement {
  const authors = unitAuthors(catalog, unit);
  return el("h1", { text: title }, [
    authors.length > 0
      ? el("span", { className: "title-authors", text: authors.join(", ") })
      : null,
  ]);
}

export function repoLinks(packages: PackageCatalogItem[]): HTMLElement | null {
  if (packages.length === 0) return null;
  const box = el("div", { className: "repo-links" }, [
    el("span", { className: "kv-label", text: t("repoLinksTitle") }),
  ]);
  for (const pkg of packages) {
    const link = el("button", {
      className: "repo-link mono",
      text: `github.com/${pkg.repo} ↗`,
      attrs: { type: "button" },
    });
    link.addEventListener("click", () => {
      void openExternalUrl(`https://github.com/${pkg.repo}`);
    });
    box.appendChild(
      el("div", { className: "repo-link-row" }, [
        el("span", { className: "credit-name", text: pkg.name }),
        el("span", { className: "credit-role", text: pkg.author }),
        link,
      ])
    );
  }
  return box;
}
