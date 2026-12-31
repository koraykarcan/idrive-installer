import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { canBeHeadUnit, CONNECTION_HELP, identifyFromText, MAP_FAMILIES, PORT_TEXT } from "../src/unitFinder.ts";

const cases = [
  ["Road Map EUROPE EAST Next 2022-1", "nbt"],
  ["NBT_O16255A", "nbt"],
  ["Road Map EUROPE EVO 2023-1", "nbtevo"],
  ["NBTevo_ID5_1803", "nbtevo"],
  ["NBT_EVO_R18272I", "nbtevo"],
  ["nbt evo", "nbtevo"],
  ["Road Map EUROPE Way 2024-1", "entrynav2"],
  ["EntryNav2", "entrynav2"],
  ["entry nav evo", "entrynav2"],
  ["EntryEVO", "entrynav2"],
  ["Road Map TÜRKİYE PREMİUM 2019", "cic"],
  ["Road Map EUROPE Route 2020-2", "entrynav"],
  ["EntryNav", "entrynav"],
  ["Road Map Europe Move 2018", "champ2"],
  ["Road Map EUROPE Live 2023-4", "mgu"],
  ["Road Map North America JOY", "mgu"],
  ["Road Map Europe Professional 2015", "ccc"],
];

for (const [text, unit] of cases) {
  test(`recognises "${text}" as ${unit}`, () => {
    assert.equal(identifyFromText(text).unit, unit);
  });
}

test("does not guess from text that fits several units", () => {
  assert.equal(identifyFromText("").kind, "none");
  assert.equal(identifyFromText("iDrive ID5 / ID6").kind, "none");
  assert.equal(identifyFromText("ID5_2403").kind, "none");
  assert.equal(identifyFromText("Navigation Professional").kind, "none");
  assert.equal(identifyFromText("Live Cockpit Plus").kind, "none");
  assert.equal(identifyFromText("NORWAY 2020").kind, "none");
  assert.equal(identifyFromText("Next Evo").kind, "ambiguous");
});

test("every map card is recognised as the unit it names", () => {
  for (const family of MAP_FAMILIES) {
    for (const word of family.mapWord.split(" / ")) {
      assert.deepEqual(identifyFromText(`Road Map EUROPE ${word} 2022-1`), family.match);
    }
  }
});

test("every result of a search has its own text, in every language", () => {
  const i18n = readFileSync(new URL("../src/i18n.ts", import.meta.url), "utf8");
  // The names that the Rust side sends: ConnectionState and PortState in core/net.rs.
  assert.deepEqual(Object.keys(CONNECTION_HELP), ["no_adapter", "no_answer", "gateway_only", "ssh_closed", "ready"]);
  assert.deepEqual(Object.keys(PORT_TEXT), ["ssh", "not_ssh", "refused", "no_answer"]);
  assert.equal(CONNECTION_HELP.ready, null);
  const keys = [...Object.values(CONNECTION_HELP), ...Object.values(PORT_TEXT)].filter(Boolean);
  assert.equal(new Set(keys).size, 8);
  for (const key of keys) assert.equal(i18n.match(new RegExp(`^ {4}${key}:`, "gm"))?.length, 3, key);
});

test("a gateway without SSH is not offered as the head unit", () => {
  const found = (ip, ssh_ports_open) => ({ ip, gateway_ip: "169.254.30.1", ssh_ports_open });
  assert.ok(!canBeHeadUnit(found("169.254.30.1", [])));
  assert.ok(canBeHeadUnit(found("169.254.30.1", [22])));
  assert.ok(canBeHeadUnit(found("169.254.199.99", [])));
});
