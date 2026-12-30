import type { ConnectionState, DiscoveredUnit, PortState, UnitFamily } from "./api";
import type { TranslationKey } from "./i18n";

/** What a search has shown and what to do next. `null`: SSH answers, so there is nothing to explain. */
export const CONNECTION_HELP: Record<ConnectionState, TranslationKey | null> = {
  no_adapter: "connNoAdapter",
  no_answer: "connNoAnswer",
  gateway_only: "connGatewayOnly",
  ssh_closed: "connSshClosed",
  ready: null,
};

export const PORT_TEXT: Record<PortState, TranslationKey> = {
  ssh: "portSsh",
  not_ssh: "portNotSsh",
  refused: "portRefused",
  no_answer: "portNoAnswer",
};

/** The car's gateway has no SSH of its own. Only an address with SSH, or another device, can be the head unit. */
export function canBeHeadUnit(unit: DiscoveredUnit): boolean {
  return unit.ssh_ports_open.length > 0 || unit.ip !== unit.gateway_ip;
}

/** Head units this app has no package for, listed so owners get a clear "no" instead of a guess. */
export type UnsupportedUnit = "entrynav" | "champ2" | "ccc" | "mgu";

export type FinderMatch =
  | { kind: "supported"; unit: UnitFamily }
  | { kind: "unsupported"; unit: UnsupportedUnit };

export type FinderResult = FinderMatch | { kind: "ambiguous" } | { kind: "none" };

export interface MapFamily {
  /** Word in the map's name, e.g. "Road Map EUROPE Next 2022-1". */
  mapWord: string;
  unitName: string;
  years: string;
  match: FinderMatch;
}

/**
 * Each BMW head unit takes its own map family, so the map's name tells them apart.
 * Map names and production ranges: BMW SI B65 13 12 and B65 09 16. Years are approximate.
 */
export const MAP_FAMILIES: readonly MapFamily[] = [
  { mapWord: "Next", unitName: "NBT (iDrive 4)", years: "2012–2018", match: { kind: "supported", unit: "nbt" } },
  { mapWord: "Evo", unitName: "NBT EVO (iDrive 4 / 5 / 6)", years: "2014+", match: { kind: "supported", unit: "nbtevo" } },
  { mapWord: "Way", unitName: "EntryNav2 (Entry Evo)", years: "2016+", match: { kind: "supported", unit: "entrynav2" } },
  { mapWord: "Premium", unitName: "CIC HIGH (iDrive 3)", years: "2008–2016", match: { kind: "supported", unit: "cic" } },
  { mapWord: "Route", unitName: "EntryNav", years: "2013–2017", match: { kind: "unsupported", unit: "entrynav" } },
  { mapWord: "Move", unitName: "CHAMP2 (Business)", years: "2010–2014", match: { kind: "unsupported", unit: "champ2" } },
  { mapWord: "Live / Joy", unitName: "MGU (iDrive 7+)", years: "2018+", match: { kind: "unsupported", unit: "mgu" } },
  { mapWord: "Professional", unitName: "CCC", years: "≤ 2008", match: { kind: "unsupported", unit: "ccc" } },
];

function tokenize(text: string): Set<string> {
  // Fold the Turkish dotted/dotless i so "Nbt Evo", "PREMİUM" and "live" match on any keyboard.
  const ascii = text.replace(/[İı]/g, "I").toUpperCase();
  return new Set(ascii.split(/[^A-Z0-9]+/).filter(Boolean));
}

/**
 * Recognises the head unit from what iDrive shows on its navigation version page, such as
 * "Road Map EUROPE Next 2022-1" or "NBT_O16255A".
 *
 * "ID5" / "ID6" are ignored on purpose: NBT EVO and EntryNav2 both use those menus.
 */
export function identifyFromText(text: string): FinderResult {
  const words = tokenize(text);
  const has = (...list: string[]): boolean => list.some((w) => words.has(w));
  const found: FinderMatch[] = [];
  const supported = (unit: UnitFamily) => found.push({ kind: "supported", unit });
  const unsupported = (unit: UnsupportedUnit) => found.push({ kind: "unsupported", unit });

  const entryName = has("ENTRYNAV", "ENTRY");
  const entryEvo = has("ENTRYNAV2", "ENTRYEVO", "ENTRYNAVEVO") || (entryName && has("EVO", "2"));
  const nbtEvo = has("NBTEVO") || (has("EVO") && !entryEvo);

  if (entryEvo || has("WAY")) supported("entrynav2");
  if (has("ROUTE") || (entryName && !entryEvo && !has("WAY"))) unsupported("entrynav");
  if (nbtEvo) supported("nbtevo");
  if (has("NEXT") || (has("NBT") && !nbtEvo)) supported("nbt");
  if (has("PREMIUM")) supported("cic");
  if (has("MOVE", "CHAMP2")) unsupported("champ2");
  // "Live Cockpit" is an equipment name, not a map: it was sold with more than one head unit.
  if (has("JOY", "MGU") || (has("LIVE") && !has("COCKPIT"))) unsupported("mgu");
  // Menus also say "Navigation Professional", so only accept the word as part of a map's name.
  if (has("CCC") || (has("PROFESSIONAL") && has("MAP"))) unsupported("ccc");

  if (found.length === 0) return { kind: "none" };
  return found.length === 1 ? found[0] : { kind: "ambiguous" };
}
