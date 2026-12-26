import { el, type PackageCatalogItem, type PackageFeature } from "./api";
import { t } from "./i18n";

const FEATURES: ReadonlyArray<[PackageFeature, string]> = [
  ["carplay", "Apple CarPlay"],
  ["android_auto", "Android Auto"],
];

/** Packages that offer something the selected one does too; the rest are behind the other button. */
export function packagesLike(
  packages: PackageCatalogItem[],
  selected: PackageCatalogItem | null
): PackageCatalogItem[] {
  if (!selected) return packages;
  return packages.filter((p) =>
    p.features.some((f) => selected.features.includes(f))
  );
}

/** The CarPlay / Android Auto buttons above the package cards. */
export function featureChoice(
  packages: PackageCatalogItem[],
  selected: PackageCatalogItem | null,
  onSelect: (pkg: PackageCatalogItem) => void
): HTMLElement {
  const buttons = el("div", {
    className: "feature-choice",
    attrs: { role: "group", "aria-label": t("featureChoiceLabel") },
  });
  for (const [feature, label] of FEATURES) {
    const first = packages.find((p) => p.features.includes(feature));
    if (!first) continue;
    const isActive = selected?.features.includes(feature) ?? false;
    const btn = el("button", {
      className: `feature-btn${isActive ? " active" : ""}`,
      text: label,
      attrs: { type: "button", "aria-pressed": String(isActive) },
    });
    btn.addEventListener("click", () => {
      if (!isActive) onSelect(first);
    });
    buttons.appendChild(btn);
  }
  return el("div", { className: "field" }, [
    el("span", { className: "feature-choice-label", text: t("featureChoiceLabel") }),
    buttons,
    selected && selected.features.length > 1
      ? el("div", { className: "field-hint", text: t("featureBothHint") })
      : null,
  ]);
}
