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
let sshOpenView;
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
  sshOpenView = await server.ssrLoadModule("/src/views/sshOpenView.ts");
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

function renderSsh(state, nbt) {
  const container = new FakeElement();
  sshOpenView.renderSshOpenView(container, state, nbt, () => {}, () => {});
  return container.all();
}

async function click(elements, key) {
  byText(elements, key).dispatchEvent(new Event("click"));
  await settled();
}

const checked = (step) => ({ state: "problem", summary: "Problems found: 1.", items: [], online_step: step, host_key_fingerprint: "SHA256:abc" });

test("the online services are changed only when the check offers it and the user confirms", async () => {
  const state = unitView.createUnitViewState("nbt", "");
  answer = () => checked(null);
  await click(renderUnit(state), "checkBtn");
  assert.ok(!byText(renderUnit(state), "onlineFixBtn") && !byText(renderUnit(state), "onlineUndoBtn"));

  answer = () => checked("fix");
  await click(renderUnit(state), "checkBtn");
  assert.ok(byText(renderUnit(state), "onlineFixBtn").disabled);
  const confirm = (key) => {
    const label = renderUnit(state).find((e) => e.className === "checkbox-label" && e.children.some((c) => c.textContent === t(key)));
    label.children[0].checked = true;
    label.children[0].dispatchEvent(new Event("change"));
  };
  confirm("onlineFixConfirm");
  assert.equal(byText(renderUnit(state), "onlineFixBtn").disabled, false);

  // Refused: the offer stays, but needs a new confirmation.
  answer = () => {
    throw "This needs SSH on port 22, not on port 31: …";
  };
  await click(renderUnit(state), "onlineFixBtn");
  assert.ok(renderUnit(state).some((e) => e.className === "banner banner-danger" && e.textContent === state.onlineError));
  assert.ok(byText(renderUnit(state), "onlineFixBtn").disabled);

  // Done: only the way back is offered.
  confirm("onlineFixConfirm");
  answer = () => ({ ...result("done"), requires_reboot: true });
  await click(renderUnit(state), "onlineFixBtn");
  assert.deepEqual(asked.filter(([command]) => command === "switch_nbt_online_cmd").map(([, args]) => args.step), ["fix", "fix"]);
  assert.ok(!byText(renderUnit(state), "onlineFixBtn") && byText(renderUnit(state), "onlineUndoBtn").disabled);
  assert.equal(state.checkReport, null);
  confirm("onlineUndoConfirm");
  await click(renderUnit(state), "onlineUndoBtn");
  assert.equal(asked.at(-1)[1].step, "undo");
  assert.ok(byText(renderUnit(state), "onlineFixBtn"));

  // There was nothing to do: nobody knows whether the other direction has something.
  confirm("onlineFixConfirm");
  answer = () => ({ ...result("nothing"), requires_reboot: false });
  await click(renderUnit(state), "onlineFixBtn");
  assert.ok(!byText(renderUnit(state), "onlineFixBtn") && !byText(renderUnit(state), "onlineUndoBtn"));
});

test("SSH is made permanent over port 31 with the connection of the NBT page", async () => {
  const state = sshOpenView.createSshOpenViewState();
  const nbt = unitView.createUnitViewState("nbt", "");
  Object.assign(nbt, { host: "169.254.1.2", password: "secret" });
  let finish;
  answer = () => new Promise((resolve) => (finish = resolve));
  await click(renderSsh(state, nbt), "permanentBtn");
  const [command, { params }] = asked.at(-1);
  assert.equal(command, "make_nbt_ssh_permanent_cmd");
  assert.deepEqual([params.host, params.port, params.password], ["169.254.1.2", 31, "secret"]);
  assert.ok(byText(renderSsh(state, nbt), "permanentRunning").disabled);
  finish(result("stored", ["1. next"]));
  await settled();
  const elements = renderSsh(state, nbt);
  assert.ok(elements.some((e) => e.textContent === "stored") && elements.some((e) => e.textContent === "1. next"));
  assert.equal(nbt.expectedHostKey, "SHA256:abc");
  // The port on the NBT page is the choice of the user.
  assert.equal(nbt.port, 22);

  answer = () => {
    throw "HOST_KEY_MISMATCH: expected SHA256:abc, head unit presented SHA256:new. Aborted before sending password.";
  };
  await click(renderSsh(state, nbt), "permanentBtn");
  assert.equal(state.permanentResult, null);
  await click(renderSsh(state, nbt), "tofuAcceptBtn");
  assert.deepEqual([nbt.expectedHostKey, state.permanentError], ["SHA256:new", null]);
});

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
test("every text of the NBT tools has a Turkish and a German translation", () => {
  const read = (file) => readFileSync(`src-tauri/src/units/${file}.rs`, "utf8").split("#[cfg(test)]")[0];
  const offStick = read("nbt").match(/pub fn write_nbt_off_stick[\s\S]*?\n}\n/)[0];
  const code = (read("nbt_ssh") + offStick).replace(/^\s*\/\/.*$/gm, "").replace(/\\\n\s*/g, "");
  const literals = [...code.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((m) => m[1].replaceAll('\\"', '"'));
  const reasons = [...code.matchAll(/Some\(format!\("([^"]+)"/g)].map((m) => m[1]);
  assert.equal(reasons.length, 4);
  const sentences = [
    ...literals.filter((text) => /^(?:[A-Z]|\d\. |\{\w+\} )[^\n]* .*\.$/.test(text) && !text.startsWith("Refused: {why}") && !text.endsWith("...")),
    ...reasons.map((why) => `Refused: ${why}. Nothing was changed.`),
  ];
  assert.ok(sentences.length > 35, `${sentences.length} texts found`);
  for (const lang of ["tr", "de"]) {
    setLang(lang);
    try {
      const english = sentences.map((text) => text.replace(/\{[^}]*\}/g, "1"));
      assert.deepEqual(english.filter((text) => backendText(text) === text), [], lang);
    } finally {
      setLang("en");
    }
  }
});
