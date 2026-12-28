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

test("a restart does not keep the host key warning of an earlier attempt", async () => {
  const state = view.createUnitViewState("nbt", "");
  state.tofuCandidateKey = "SHA256:old";
  state.tofuErrorDetail = "HOST_KEY_MISMATCH: old";
  const container = new FakeElement();
  let finished;
  const done = new Promise((resolve) => (finished = resolve));
  restart = () => {
    assert.equal(state.tofuErrorDetail, null, "cleared before the restart");
    throw "No HSFZ gateway found.";
  };
  view.renderUnitView(container, state, [], { onIdentify() {} }, () => state.opError && state.busyAction === null && finished());
  container.all().find((e) => e.textContent === t("rebootBtn")).dispatchEvent(new Event("click"));
  await done;
  assert.equal(state.opError, "No HSFZ gateway found.");
  assert.equal(state.tofuErrorDetail, null);
  assert.equal(state.tofuCandidateKey, null);
});
