import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, beforeEach, test } from "node:test";
import { createServer } from "vite";

/** Just enough of a page to build the views and press their buttons. */
class FakeElement extends EventTarget {
  children = [];
  style = {};
  classList = { toggle() {} };
  textContent = "";
  className = "";
  setAttribute(name, value) {
    this[`attr_${name}`] = value;
  }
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
let unitView;
let t;
let setLang;
let backendText;
/** What the Rust side answers to a command. */
let answer;
let asked;

const DRIVE = { id: "disk4", label: "STICK", mount_point: "/Volumes/STICK", filesystem: "FAT32", size_bytes: 8e9, is_fat32: true };

before(async () => {
  globalThis.localStorage = { getItem: () => "en", setItem: () => {} };
  globalThis.document = {
    createElement: () => new FakeElement(),
    createTextNode: (text) => Object.assign(new FakeElement(), { textContent: text }),
    documentElement: {},
  };
  globalThis.window = {
    __TAURI_INTERNALS__: {
      invoke: async (command, args) => {
        if (command === "fetch_releases_cmd") return { releases: [], offline: false };
        if (command === "list_usb_drives_cmd") return [DRIVE];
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
  unitView = await server.ssrLoadModule("/src/views/unitView.ts");
  ({ t, setLang } = await server.ssrLoadModule("/src/i18n.ts"));
  ({ backendText } = await server.ssrLoadModule("/src/backendText.ts"));
});

after(() => server?.close());

beforeEach(() => {
  asked = [];
});

const settled = () => new Promise((resolve) => setTimeout(resolve, 20));
const byText = (elements, key) => elements.find((e) => e.textContent === t(key));
const result = (message, details = []) => ({
  success: true,
  message,
  verified: true,
  requires_reboot: false,
  host_key_fingerprint: "SHA256:abc",
  details,
});

function renderUnit(state) {
  const container = new FakeElement();
  unitView.renderUnitView(container, state, [], { onIdentify() {} }, () => {});
  return container.all();
}

async function click(elements, key) {
  byText(elements, key).dispatchEvent(new Event("click"));
  await settled();
}

test("the emergency stick is offered only for the NBT and writes only to the chosen drive", async () => {
  for (const unit of ["entrynav2", "nbtevo", "nbtevo_id4"]) {
    assert.ok(!byText(renderUnit(unitView.createUnitViewState(unit, "")), "offStickOpenBtn"), unit);
  }
  const state = unitView.createUnitViewState("nbt", "");
  assert.ok(!byText(renderUnit(state), "offStickBtn"));
  await click(renderUnit(state), "offStickOpenBtn");
  answer = () => result("ready");
  assert.equal(byText(renderUnit(state), "offStickBtn").disabled, false);
  await click(renderUnit(state), "offStickBtn");
  assert.deepEqual(asked, [["write_nbt_off_stick_cmd", { usbMount: DRIVE.mount_point }]]);
  assert.ok(renderUnit(state).some((e) => e.textContent === "ready"));
});

/** The texts are read from the source, so a changed or new one cannot lose its translation. */
test("every text of the NBT tools has a Turkish translation", () => {
  const read = (file) => readFileSync(`src-tauri/src/units/${file}.rs`, "utf8").split("#[cfg(test)]")[0];
  const offStick = read("nbt").match(/pub fn write_nbt_off_stick[\s\S]*?\n}\n/)[0];
  const code = offStick.replace(/^\s*\/\/.*$/gm, "").replace(/\\\n\s*/g, "");
  const literals = [...code.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((m) => m[1].replaceAll('\\"', '"'));
  const sentences = literals.filter((text) => /^(?:[A-Z]|\d\. |\{\w+\} )[^\n]* .*\.$/.test(text) && !text.endsWith("..."));
  assert.ok(sentences.length > 5, `${sentences.length} texts found`);
  setLang("tr");
  try {
    const english = sentences.map((text) => text.replace(/\{[^}]*\}/g, "1"));
    assert.deepEqual(english.filter((text) => backendText(text) === text), []);
  } finally {
    setLang("en");
  }
});
