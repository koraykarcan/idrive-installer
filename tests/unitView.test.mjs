import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { createServer } from "vite";

/** Just enough of a page to build the view and press its buttons. */
class FakeElement extends EventTarget {
  children = [];
  style = {};
  classList = { toggle() {} };
  textContent = "";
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
let restart;

before(async () => {
  globalThis.localStorage = { getItem: () => "en", setItem: () => {} };
  globalThis.document = {
    createElement: () => new FakeElement(),
    createTextNode: () => new FakeElement(),
  };
  globalThis.window = {
    __TAURI_INTERNALS__: {
      invoke: async (command) => (command === "reboot_unit_cmd" ? restart() : { releases: [], offline: false }),
    },
  };
  server = await createServer({
    server: { middlewareMode: true, hmr: false, ws: false },
    appType: "custom",
    logLevel: "error",
  });
  view = await server.ssrLoadModule("/src/views/unitView.ts");
  ({ t } = await server.ssrLoadModule("/src/i18n.ts"));
});

after(() => server?.close());

/** Presses the restart button and waits for the error that `restart` throws. */
async function pressRestart(state) {
  const container = new FakeElement();
  let finished;
  const done = new Promise((resolve) => (finished = resolve));
  view.renderUnitView(container, state, [], { onIdentify() {} }, () => state.opError && state.busyAction === null && finished());
  container.all().find((e) => e.textContent === t("rebootBtn")).dispatchEvent(new Event("click"));
  await done;
}

function shown(state, text) {
  const container = new FakeElement();
  view.renderUnitView(container, state, [], { onIdentify() {} }, () => {});
  return container.all().find((e) => e.textContent === text);
}

test("a restart does not keep the host key warning of an earlier attempt", async () => {
  const state = view.createUnitViewState("nbt", "");
  state.tofuCandidateKey = "SHA256:old";
  state.tofuErrorDetail = "HOST_KEY_MISMATCH: old";
  restart = () => {
    assert.equal(state.tofuErrorDetail, null, "cleared before the restart");
    throw "No HSFZ gateway found.";
  };
  await pressRestart(state);
  assert.equal(state.opError, "No HSFZ gateway found.");
  assert.equal(state.tofuErrorDetail, null);
  assert.equal(state.tofuCandidateKey, null);
});

test("only an installation or removal on another page counts as busy elsewhere", () => {
  const pages = (busyAction) => [
    { unit: "entrynav2", busyAction: null },
    { unit: "nbt", busyAction },
    { unit: "nbtevo", busyAction: null },
  ];
  for (const [busyAction, busy] of [["install", true], ["uninstall", true], ["reboot", false], ["usb", false], [null, false]]) {
    assert.equal(view.isBusyElsewhere("entrynav2", pages(busyAction)), busy, busyAction);
    assert.equal(view.isBusyElsewhere("nbtevo", pages(busyAction)), busy, busyAction);
    assert.equal(view.isBusyElsewhere("nbt", pages(busyAction)), false, `own page: ${busyAction}`);
  }
});

test("a page waits for the installation on another page", () => {
  const state = view.createUnitViewState("nbt", "");
  state.probeResult = { matches_expected: true, warnings: [], details: [] };
  const page = (busyElsewhere) => {
    const container = new FakeElement();
    view.renderUnitView(container, state, [], { onIdentify() {}, busyElsewhere }, () => {});
    const withText = (key) => container.all().find((e) => e.textContent === t(key));
    return { remove: withText("uninstallBtn"), hint: withText("busyElsewhereHint") };
  };
  assert.equal(page(false).remove.disabled, false);
  assert.equal(page(false).hint, undefined);
  assert.equal(page(true).remove.disabled, true);
  assert.ok(page(true).hint);
});

test("a changed host key can be accepted only when the new one is known", async () => {
  const state = view.createUnitViewState("nbt", "");
  state.expectedHostKey = "SHA256:old";
  const fail = async (error) => {
    restart = () => {
      throw error;
    };
    await pressRestart(state);
  };

  await fail("HOST_KEY_MISMATCH: expected SHA256:old, no other key was seen.");
  assert.ok(shown(state, t("tofuWarningTitle")));
  assert.equal(shown(state, t("tofuAcceptBtn")), undefined);

  await fail("Remote mkdir/cat failed (exit 1) for /tmp/x: host key fingerprint SHA256:other");
  assert.equal(shown(state, t("tofuWarningTitle")), undefined);

  await fail(
    "HOST_KEY_MISMATCH: expected SHA256:old, head unit presented SHA256:new+/9. Aborted before sending password. The work that was started may still go on.",
  );
  assert.equal(state.expectedHostKey, "SHA256:old");
  shown(state, t("tofuAcceptBtn")).dispatchEvent(new Event("click"));
  assert.equal(state.expectedHostKey, "SHA256:new+/9");
});
