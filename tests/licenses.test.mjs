import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");

test("the about page names the same license for a package as its own page", () => {
  const catalog = [...read("../src-tauri/src/releases/catalog.rs").matchAll(/\brepo: "([^"]+)",[\s\S]*?\blicense: "([^"]+)"/g)];
  const credits = [...read("../src/views/aboutView.ts").matchAll(/\blicense: "([^"]+)",\s*url: "([^"]+)"/g)];
  assert.equal(catalog.length, 9);
  for (const [, repo, license] of catalog) {
    const credit = credits.find(([, , url]) => url === `https://github.com/${repo}`);
    assert.equal(credit?.[1], license, repo);
  }
  // A name that says nothing about the license.
  for (const [, license] of credits) assert.doesNotMatch(license, /upstream|community/i);
});
