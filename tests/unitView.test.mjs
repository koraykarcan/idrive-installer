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
let setLang;
let restart;
/** What the Rust side answers to an installation or a removal. */
let change;

before(async () => {
  globalThis.localStorage = { getItem: () => "en", setItem: () => {} };
  globalThis.document = {
    createElement: () => new FakeElement(),
    createTextNode: () => new FakeElement(),
    documentElement: {},
  };
  globalThis.window = {
    __TAURI_INTERNALS__: {
      invoke: async (command) => {
        if (command === "reboot_unit_cmd") return restart();
        if (command === "install_ssh_package_cmd" || command === "uninstall_ssh_package_cmd") return change(command);
        return { releases: [], offline: false };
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

/** A page on which everything is ready for an installation and a removal. */
function readyState() {
  const state = view.createUnitViewState("nbt", "nbt_valinet");
  state.probeResult = { matches_expected: true, warnings: [], details: [] };
  state.releases = [
    { tag_name: "v1", name: "", notes: "", channel: "stable", recommended: true, asset: { name: "x.zip", size: 1 } },
  ];
  state.releasesLoadedForPkg = state.selectedPackageId;
  return state;
}

function renderPage(state, busyElsewhere, rerender = () => {}) {
  const container = new FakeElement();
  view.renderUnitView(container, state, [], { onIdentify() {}, busyElsewhere }, rerender);
  const withText = (key) => container.all().find((e) => e.textContent === t(key));
  return {
    install: withText("installBtn"),
    remove: withText("uninstallBtn"),
    hint: (key) => Boolean(withText(key)),
    shows: (text) => container.all().some((e) => e.textContent === text),
  };
}

test("work on another page gives a hint and leaves the buttons usable", () => {
  for (const busyElsewhere of [false, true]) {
    const page = renderPage(readyState(), busyElsewhere);
    assert.equal(page.install.disabled, false);
    assert.equal(page.remove.disabled, false);
    assert.equal(page.hint("busyElsewhereHint"), busyElsewhere);
  }
  // It does not hide what keeps a button of this page disabled.
  const unknownUnit = renderPage({ ...readyState(), probeResult: null }, true);
  assert.ok(unknownUnit.install.disabled && unknownUnit.remove.disabled);
  assert.ok(unknownUnit.hint("probeRequiredHint") && unknownUnit.hint("busyElsewhereHint"));
  const noRelease = renderPage({ ...readyState(), releases: [] }, true);
  assert.ok(noRelease.install.disabled && !noRelease.remove.disabled);
  assert.ok(noRelease.hint("releaseRequiredHint") && noRelease.hint("busyElsewhereHint"));
});

test("a click during work on another page shows why it was refused", async () => {
  const refusal =
    "Not started: another installation, removal or check of this app is still running. Wait until it has ended, then try again.";
  const asked = [];
  change = (command) => {
    asked.push(command);
    throw refusal;
  };
  try {
    for (const [lang, text] of [["en", refusal], ["tr", "Başlatılmadı: bu uygulamanın başka bir kurulum, kaldırma veya kontrol işlemi hâlâ sürüyor. Bitmesini bekleyip tekrar deneyin."], ["de", "Nicht gestartet: eine andere Installation, Entfernung oder Prüfung dieser App läuft noch. Warte, bis sie fertig ist, und versuch es erneut."]]) {
      setLang(lang);
      for (const button of ["install", "remove"]) {
        const state = readyState();
        await new Promise((resolve) => {
          const rerender = () => state.busyAction === null && resolve();
          renderPage(state, true, rerender)[button].dispatchEvent(new Event("click"));
          assert.notEqual(state.busyAction, null);
        });
        const page = renderPage(state, true);
        assert.ok(page.shows(text), `${lang}: ${button}`);
        assert.equal(page[button].disabled, false);
      }
    }
  } finally {
    setLang("en");
  }
  assert.deepEqual(asked, Array(3).fill(["install_ssh_package_cmd", "uninstall_ssh_package_cmd"]).flat());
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
