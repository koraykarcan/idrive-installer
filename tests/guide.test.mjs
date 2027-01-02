import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { GLOSSARY, GUIDES } from "../src/guide.ts";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8").replace(/\r\n/g, "\n");

// api.ts and i18n.ts are read as text: they cannot be imported without a bundler and a window.
const i18n = read("../src/i18n.ts");

/** The label keys of one language. */
function labels(lang) {
  const block = i18n.match(new RegExp(`^  ${lang}: \\{\\n([\\s\\S]*?)^  \\},`, "m"));
  assert.ok(block, `no "${lang}" block in i18n.ts`);
  return new Set([...block[1].matchAll(/^ {4}(\w+):/gm)].map((m) => m[1]));
}
const LABELS = [labels("tr"), labels("en"), labels("de")];

const hostList = read("../src/api.ts").match(/ALLOWED_EXTERNAL_HOSTS = new Set\(\[([^\]]*)\]/);
assert.ok(hostList, "no ALLOWED_EXTERNAL_HOSTS in api.ts");
const HOSTS = new Set([...hostList[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]));

/** Every [Turkish, English, German] triple inside a value. */
function pairs(value) {
  if (!value || typeof value !== "object") return [];
  if (Array.isArray(value) && value.length === 3 && value.every((v) => typeof v === "string")) return [value];
  return Object.values(value).flatMap(pairs);
}

/** Every string inside a value. */
function strings(value) {
  if (typeof value === "string") return [value];
  return Object.values(value).flatMap(strings);
}

for (const [name, content] of [...Object.entries(GUIDES), ["glossary", GLOSSARY]]) {
  test(`${name}: no text is empty`, () => {
    for (const text of strings(content)) assert.ok(text.trim());
  });

  test(`${name}: every language names the same, existing buttons`, () => {
    const all = pairs(content);
    assert.ok(all.length > 5);
    for (const pair of all) {
      const keys = (text) => [...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
      assert.deepEqual(keys(pair[0]), keys(pair[1]), pair[0]);
      assert.deepEqual(keys(pair[2]), keys(pair[1]), pair[2]);
      pair.forEach((text, i) => {
        for (const key of keys(text)) assert.ok(LABELS[i].has(key), `no label "${key}" for "${text}"`);
      });
    }
  });
}

test("every guide link is https on a host the app opens", () => {
  for (const [unit, guide] of Object.entries(GUIDES)) {
    assert.ok(guide.links.length > 0, unit);
    for (const { url } of guide.links) {
      const { protocol, hostname } = new URL(url);
      assert.equal(protocol, "https:", url);
      assert.ok(HOSTS.has(hostname), url);
    }
  }
});

test("the NBT guide says not to force TERMINAL_UI wherever it names it", () => {
  const texts = strings(GUIDES.nbt);
  assert.ok(texts.some((t) => t.includes("REMOTE_HMI must be active")));
  const terminal = texts.filter((t) => t.includes("TERMINAL_UI"));
  assert.equal(terminal.length, 6);
  for (const text of terminal) {
    assert.match(text, /never force|asla zorlama|not have TERMINAL_UI forced|zorla açtırmayın|erzwinge es niemals|TERMINAL_UI nicht erzwingen/);
  }
});

test("Turkish, English and German UI labels use the same keys", () => {
  const [tr, en, de] = LABELS;
  assert.deepEqual([...tr].sort(), [...en].sort());
  assert.deepEqual([...de].sort(), [...en].sort());
});

test("the German guide keeps its warnings", () => {
  const all = pairs(GUIDES);
  // [a part of the English text, what the German text has to say]
  const warnings = [
    ["may not work on it", /funktioniert das Paket darauf möglicherweise nicht\./],
    [
      "The car's own Wi-Fi settings are put back first",
      /Zuerst werden die eigenen Wi-Fi-Einstellungen des Autos wiederhergestellt, und die Einstellungen des Pakets werden gelöscht\./,
    ],
    ["so do not restart the head unit", /starte die Headunit deshalb nicht neu\./],
    ["while the files of a valinet package were being sent", /starte die Headunit nicht neu:/],
    ["The head unit goes on with the installation by itself", /starte die Headunit nicht neu und/],
    ["Do not restart the head unit again and again", /Starte die Headunit nicht immer wieder neu\./],
    ["Stop restarting it", /^Hör auf, sie neu zu starten/],
    ["Do not keep restarting the head unit", /Starte die Headunit nicht immer wieder neu\./],
    ["never force it", /erzwinge es niemals/],
    ["Do not have TERMINAL_UI forced on", /Lass TERMINAL_UI nicht erzwingen\./],
  ];
  for (const [english, german] of warnings) {
    const texts = all.filter((text) => text[1].includes(english));
    assert.ok(texts.length > 0, english);
    for (const text of texts) assert.match(text[2], german);
  }
});

test("the German FSC warning names the backup link as it is on screen", () => {
  const { warning, links } = GUIDES.nbtevo;
  assert.ok(links.some(({ label }) => label.includes("FSC backup")));
  assert.match(warning[2], /Link "FSC backup"/);
});

test("every language of the NBT guide says how long to hold BACK before OPTION", () => {
  const texts = pairs(GUIDES.nbt).filter(([, en]) => /hold BACK/i.test(en) && en.includes("OPTION >"));
  assert.equal(texts.length, 2);
  for (const [tr, en, de] of texts) {
    assert.match(tr, /CarPlay \/ Android Auto ekranı açılana kadar BACK düğmesini basılı tutun, sonra OPTION >/);
    assert.match(en, /hold BACK until the CarPlay \/ Android Auto screen opens, then /i);
    assert.match(de, /halte BACK gedrückt, bis sich der CarPlay- \/ Android-Auto-Bildschirm öffnet, /i);
  }
});
