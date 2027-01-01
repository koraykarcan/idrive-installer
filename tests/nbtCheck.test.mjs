import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { createServer } from "vite";

/** Just enough of a page to build the view and press its buttons. */
class FakeElement extends EventTarget {
  children = [];
  style = {};
  classList = { toggle() {} };
  textContent = "";
  className = "";
  setAttribute() {}
  appendChild(child) {
    this.children.push(child);
    return child;
  }
  replaceChildren() {
    this.children = [];
  }
  all() {
    return [this, ...this.children.flatMap((child) => child.all())];
  }
}

let server;
let view;
let t;
let setLang;
let backendText;
/** What the Rust side answers to a command. */
let answer;
const asked = [];

before(async () => {
  globalThis.localStorage = { getItem: () => "en", setItem: () => {} };
  globalThis.document = {
    createElement: () => new FakeElement(),
    createTextNode: () => new FakeElement(),
    documentElement: {},
  };
  globalThis.window = {
    __TAURI_INTERNALS__: {
      invoke: async (command, args) => {
        if (command === "fetch_releases_cmd") return { releases: [], offline: false };
        asked.push([command, args]);
        return answer(command, args);
      },
    },
  };
  server = await createServer({
    server: { middlewareMode: true, hmr: false, ws: false },
    appType: "custom",
    logLevel: "error",
  });
  view = await server.ssrLoadModule("/src/views/unitView.ts");
  ({ t, setLang } = await server.ssrLoadModule("/src/i18n.ts"));
  ({ backendText } = await server.ssrLoadModule("/src/backendText.ts"));
});

after(() => server?.close());

function render(state, rerender = () => {}) {
  const container = new FakeElement();
  view.renderUnitView(container, state, [], { onIdentify() {} }, rerender);
  return container.all();
}

/** Presses a button and waits until its work has ended. */
async function press(state, label) {
  await new Promise((resolve) => {
    const button = render(state, () => state.busyAction === null && resolve()).find((e) => e.textContent === t(label));
    button.dispatchEvent(new Event("click"));
    assert.notEqual(state.busyAction, null);
    // A second click while it runs.
    assert.ok(render(state).find((e) => e.textContent === t("installBtn")).disabled);
  });
}

const report = (state, items) => ({ state, summary: "Problems found: 1.", items, host_key_fingerprint: "SHA256:abc" });

test("the check shows problems first and never colours an unknown answer green", async () => {
  const state = view.createUnitViewState("nbt", "");
  answer = () =>
    report("problem", [
      { state: "ok", text: "fine", action: null },
      { state: "unknown", text: "Could not check which version runs.", action: null },
      { state: "problem", text: "broken", action: "do this" },
    ]);
  await press(state, "checkBtn");
  assert.equal(asked.at(-1)[0], "check_nbt_cmd");
  assert.equal(state.expectedHostKey, "SHA256:abc");
  const elements = render(state);
  const at = (text) => elements.findIndex((e) => e.textContent === text);
  assert.ok(at("broken") > 0 && at("broken") < at("do this"));
  assert.ok(at("do this") < at("Could not check which version runs.") && at("Could not check which version runs.") < at("fine"));
  const badges = elements.filter((e) => e.className.startsWith("badge ") && [t("checkStateOk"), t("checkStateProblem"), t("checkStateUnknown")].includes(e.textContent));
  assert.deepEqual(
    badges.map((e) => [e.textContent, e.className]),
    [
      [t("checkStateProblem"), "badge badge-danger"],
      [t("checkStateUnknown"), "badge badge-warn"],
      [t("checkStateOk"), "badge badge-success"],
    ]
  );
  assert.ok(elements.some((e) => e.textContent === "Problems found: 1." && e.className === "banner banner-danger"));
  // Not known as a whole.
  state.checkReport = { ...report("unknown", []), summary: "No problem found, but not everything could be checked (2)." };
  assert.ok(render(state).some((e) => e.textContent === state.checkReport.summary && e.className === "banner banner-warn"));
});

test("a failed check shows its reason and no old result", async () => {
  const state = view.createUnitViewState("nbt", "");
  state.checkReport = report("ok", [{ state: "ok", text: "from before", action: null }]);
  state.expectedHostKey = "SHA256:old";
  answer = () => {
    throw "HOST_KEY_MISMATCH: expected SHA256:old, head unit presented SHA256:new. Aborted before sending password.";
  };
  await press(state, "checkBtn");
  assert.equal(state.checkReport, null);
  assert.equal(state.tofuCandidateKey, "SHA256:new");
  assert.equal(state.expectedHostKey, "SHA256:old");
  assert.ok(render(state).some((e) => e.textContent === state.checkError && e.className === "banner banner-danger"));
});

test("only the NBT has a check, and all have logs", () => {
  for (const [unit, hasCheck] of [["nbt", true], ["entrynav2", false], ["nbtevo", false]]) {
    const elements = render(view.createUnitViewState(unit, ""));
    assert.equal(elements.some((e) => e.textContent === t("checkBtn")), hasCheck, unit);
    assert.ok(elements.some((e) => e.textContent === t("unitLogsBtn")), unit);
    assert.ok(elements.some((e) => e.textContent === t("unitLogsHint")), unit);
  }
});

test("saved logs show what is missing, and a closed window saves nothing", async () => {
  const state = view.createUnitViewState("nbtevo", "");
  let picked = "/x/logs.zip";
  let saved = { complete: true, message: "Logs of the head unit saved (files: 5): /x/logs.zip", missing: [], host_key_fingerprint: "SHA256:abc" };
  answer = (command, args) => {
    if (command === "plugin:dialog|save") {
      assert.match(args.options.defaultPath, /^idrive-nbtevo-logs-[\dT-]+\.zip$/);
      return picked;
    }
    assert.equal(command, "save_unit_logs_cmd");
    assert.deepEqual([args.unit, args.path], ["nbtevo", "/x/logs.zip"]);
    return saved;
  };
  const save = () =>
    new Promise((resolve) => {
      let started = false;
      const rerender = () => {
        if (state.busyAction === "logs") started = true;
        else if (started) resolve();
      };
      render(state, rerender).find((e) => e.textContent === t("unitLogsBtn")).dispatchEvent(new Event("click"));
    });

  await save();
  assert.ok(render(state).some((e) => e.className === "banner banner-success" && e.children[0]?.textContent === saved.message));
  assert.ok(render(state).some((e) => e.textContent === t("unitLogsLook")));

  saved = {
    ...saved,
    complete: false,
    message: "Only a part of the logs was saved (files: 1, missing: 1): /x/logs.zip",
    missing: [{ name: "/dev/shmem/nbt-aad.log", reason: "could not be read (exit 1)" }],
  };
  await save();
  const elements = render(state);
  assert.ok(elements.some((e) => e.className === "banner banner-warn" && e.children[0]?.textContent === saved.message));
  assert.ok(!elements.some((e) => e.className === "banner banner-success"));
  assert.ok(elements.some((e) => e.textContent.endsWith("\n/dev/shmem/nbt-aad.log: could not be read (exit 1)")));

  picked = null;
  const before = asked.length;
  render(state, () => assert.fail("nothing to show")).find((e) => e.textContent === t("unitLogsBtn")).dispatchEvent(new Event("click"));
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.deepEqual(asked.slice(before).map(([command]) => command), ["plugin:dialog|save"]);
});

test("every text about the logs of a head unit has a Turkish and a German translation", () => {
  const code = readFileSync("src-tauri/src/units/unit_logs.rs", "utf8").split("#[cfg(test)]")[0];
  const reasons = [...code.matchAll(/\bmiss\([^;]*?,\s*(?:format!\()?"([^"]+)"/g)].map((m) => m[1]);
  assert.ok(reasons.length >= 10, reasons.join("\n"));
  const texts = [...code.matchAll(/"((?:Logs of|Only a part|The head unit has|The logs of|Failed to build)[^"]*)"/g)].map((m) => m[1]);
  assert.equal(texts.length, 6, texts.join("\n"));
  for (const lang of ["tr", "de"]) {
    setLang(lang);
    try {
      for (const text of [...reasons, ...texts, "a file with an unusual name"]) {
        const english = text.replace(/\{[^}]*\}/g, "1");
        assert.notEqual(backendText(english), english, `${lang}: not translated: ${english}`);
      }
    } finally {
      setLang("en");
    }
  }
});

/** The texts are read from the source, so a changed or new one cannot lose its translation. */
test("every text of the check has a Turkish and a German translation", () => {
  const source = readFileSync("src-tauri/src/units/nbt_check.rs", "utf8").split("#[cfg(test)]")[0];
  const code = source.replace(/^\s*\/\/.*$/gm, "");
  const literals = [...code.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((m) => m[1].replaceAll('\\"', '"'));
  const sentences = literals.filter((text) => /^[A-Z][^\n]* .*\.$/.test(text) && !text.startsWith("Could not check {what}"));
  const unknown = [...code.matchAll(/\bunknown\(\s*"([^"]+)"/g)].map((m) => `Could not check ${m[1]}.`);
  assert.ok(sentences.length > 60 && unknown.length > 12, `${sentences.length} and ${unknown.length} texts found`);
  for (const lang of ["tr", "de"]) {
    setLang(lang);
    try {
      for (const text of [...sentences, ...unknown]) {
        const english = text.replace(/\{[^}]*\}/g, "1");
        // Only for the session log, which stays English.
        if (english.startsWith("Checking the NBT at ")) continue;
        assert.notEqual(backendText(english), english, `${lang}: not translated: ${english}`);
      }
    } finally {
      setLang("en");
    }
  }
});
