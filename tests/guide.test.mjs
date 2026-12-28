import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { GLOSSARY, GUIDES } from "../src/guide.ts";

const i18n = readFileSync(new URL("../src/i18n.ts", import.meta.url), "utf8");
const labels = new Set([...i18n.matchAll(/^ {4}(\w+):/gm)].map((m) => m[1]));

/** Every [Turkish, English] pair inside a value. */
function pairs(value) {
  if (!value || typeof value !== "object") return [];
  if (Array.isArray(value) && value.length === 2 && value.every((v) => typeof v === "string")) return [value];
  return Object.values(value).flatMap(pairs);
}

for (const [name, content] of [...Object.entries(GUIDES), ["glossary", GLOSSARY]]) {
  test(`${name}: both languages name the same, existing buttons`, () => {
    const all = pairs(content);
    assert.ok(all.length > 5);
    for (const [tr, en] of all) {
      assert.ok(tr.trim() && en.trim());
      const keys = (text) => [...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
      assert.deepEqual(keys(tr), keys(en), tr);
      for (const key of keys(tr)) assert.ok(labels.has(key), `no label "${key}"`);
    }
  });
}
