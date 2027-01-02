import assert from "node:assert/strict";
import { after, before, beforeEach, mock, test } from "node:test";
import { createServer } from "vite";

/** Just enough of a page to build the views and press their buttons. */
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
let extraAppsView;
let unitView;
let sidebar;
let t;
let setLang;
let backendText;
/** What the Rust side answers to a command. */
let answer;
let asked;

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
        asked.push([command, args]);
        return answer(command);
      },
    },
  };
  server = await createServer({
    server: { middlewareMode: true, hmr: false, ws: false },
    appType: "custom",
    logLevel: "error",
  });
  extraAppsView = await server.ssrLoadModule("/src/views/extraAppsView.ts");
  unitView = await server.ssrLoadModule("/src/views/unitView.ts");
  sidebar = await server.ssrLoadModule("/src/views/sidebar.ts");
  ({ t, setLang } = await server.ssrLoadModule("/src/i18n.ts"));
  ({ backendText } = await server.ssrLoadModule("/src/backendText.ts"));
});

after(() => server?.close());

beforeEach(() => {
  asked = [];
  answer = () => undefined;
});

const settled = () => new Promise((resolve) => setTimeout(resolve, 20));
const MAC = { version: "1.0.0", os: "macos", arch: "aarch64", repo: "a/b" };
const byText = (elements, key) => elements.find((e) => e.textContent === t(key));

function render(state, appInfo = MAC) {
  const container = new FakeElement();
  extraAppsView.renderExtraAppsView(container, appInfo, state, () => {});
  return container.all();
}

function confirm(state) {
  const label = render(state).find((e) => e.className === "checkbox-label");
  label.children[0].checked = true;
  label.children[0].dispatchEvent(new Event("change"));
}

async function press(elements, key) {
  byText(elements, key).dispatchEvent(new Event("click"));
  await settled();
}

const WARNINGS = ["Others", "Unit", "Driving", "CarPlay", "Together", "Lost", "Remove"].map((name) => `deckWarn${name}`);

test("iDriveDeck is opened only after the warning is confirmed", async () => {
  const state = extraAppsView.createExtraAppsViewState();
  for (const key of ["deckWhat", "deckUnits", ...WARNINGS]) assert.ok(byText(render(state), key), key);
  assert.ok(byText(render(state), "deckOpenBtn").disabled);
  await press(render(state), "deckOpenBtn");
  assert.deepEqual(asked, []);

  confirm(state);
  // The system is not known yet: on Linux there is nothing to open.
  assert.ok(byText(render(state, null), "deckOpenBtn").disabled);
  assert.equal(byText(render(state), "deckOpenBtn").disabled, false);

  let finish;
  answer = () => new Promise((resolve) => (finish = resolve));
  await press(render(state), "deckOpenBtn");
  assert.deepEqual(asked.map(([command]) => command), ["open_idrivedeck_cmd"]);
  assert.ok(byText(render(state), "deckOpening").disabled);
  finish({ success: true, message: "opened", details: ["SHA-256: abc"] });
  await settled();
  const elements = render(state);
  assert.ok(elements.some((e) => e.textContent === "opened") && elements.some((e) => e.textContent === "SHA-256: abc"));
  // Its page can be shown again.
  assert.equal(byText(elements, "deckOpenBtn").disabled, false);
});

test("the page takes back that the installer is open once it has ended", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const turns = async () => {
      for (let i = 0; i < 20; i++) await new Promise((resolve) => setImmediate(resolve));
    };
    for (const end of ["closed", "lost"]) {
      const state = extraAppsView.createExtraAppsViewState();
      confirm(state);
      let now = "open";
      answer = (command) => (command === "idrivedeck_state_cmd" ? now : { success: true, message: "opened", details: [] });
      const open = async () => {
        byText(render(state), "deckOpenBtn").dispatchEvent(new Event("click"));
        await turns();
      };
      const says = (text) => render(state).some((e) => e.textContent === text);
      await open();
      // Its page is shown again: still one question at a time.
      await open();
      asked = [];
      mock.timers.tick(2000);
      await turns();
      assert.deepEqual(asked.map(([command]) => command), ["idrivedeck_state_cmd"]);
      assert.ok(says("opened"));

      now = end;
      mock.timers.tick(2000);
      await turns();
      assert.ok(!says("opened"));
      assert.equal(says(t("deckLost")), end === "lost");
      if (end === "lost") {
        // The wait goes on, also when somebody tries too early.
        answer = (command) => {
          if (command === "idrivedeck_state_cmd") return now;
          throw "refused";
        };
        await open();
        assert.ok(says("refused") && says(t("deckLost")));
        now = "closed";
        mock.timers.tick(2000);
        await turns();
        assert.ok(!says(t("deckLost")));
        answer = (command) => (command === "idrivedeck_state_cmd" ? now : { success: true, message: "opened", details: [] });
      }
      // Nobody asks any more.
      asked = [];
      mock.timers.tick(10_000);
      await turns();
      assert.deepEqual(asked, []);
      now = "closed";
      await open();
      assert.ok(says("opened") && !says(t("deckLost")));
      mock.timers.tick(2000);
      await turns();
    }
  } finally {
    mock.timers.reset();
  }
});

test("a failed download and a missing SHA-256 are shown as errors", async () => {
  for (const message of [
    "Download failed for https://github.com/a.zip: connection closed",
    "SHA-256 mismatch for https://github.com/a.zip: expected aa, got bb. Download refused.",
    "GitHub gives no SHA-256 for a.zip, so the file cannot be checked. Nothing was downloaded.",
  ]) {
    const state = extraAppsView.createExtraAppsViewState();
    confirm(state);
    answer = () => {
      throw message;
    };
    await press(render(state), "deckOpenBtn");
    assert.equal(state.result, null);
    for (const lang of ["en", "tr", "de"]) {
      setLang(lang);
      const shown = render(state).filter((e) => e.className === "banner banner-danger");
      assert.deepEqual(shown.map((e) => e.textContent), [backendText(message)]);
      assert.equal(backendText(message) === message, lang === "en", message);
    }
    setLang("en");
    // It can be tried again.
    assert.equal(byText(render(state), "deckOpenBtn").disabled, false);
  }
});

test("on Linux only the pages of the project can be opened", async () => {
  const state = { ...extraAppsView.createExtraAppsViewState(), confirmed: true };
  const elements = render(state, { ...MAC, os: "linux" });
  assert.ok(byText(elements, "deckLinux") && byText(elements, "deckWarnUnit"));
  assert.ok(!byText(elements, "deckOpenBtn") && !elements.some((e) => e.className === "checkbox-label"));
  for (const key of ["deckReleasesBtn", "deckProjectBtn", "deckRecoveryBtn"]) await press(elements, key);
  const project = "https://github.com/inotbarnacle/iDriveDeck";
  assert.deepEqual(
    asked.map(([command, args]) => [command, args.url]),
    [`${project}/releases`, project, `${project}/releases/tag/installer-v0.7.22`].map((url) => ["plugin:opener|open_url", url])
  );
});

test("only the pages of NBT EVO with iDrive 6 and EntryNav2 lead to it", async () => {
  let opened = 0;
  const nav = { onIdentify() {}, onOpenGuide() {}, onOpenUnit() {}, onOpenExtraApps: () => opened++ };
  for (const [unit, offered] of [["nbtevo", true], ["entrynav2", true], ["nbt", false], ["nbtevo_id4", false]]) {
    const container = new FakeElement();
    unitView.renderUnitView(container, unitView.createUnitViewState(unit, ""), [], nav, () => {});
    const button = byText(container.all(), "deckCardBtn");
    assert.equal(Boolean(button), offered, unit);
    button?.dispatchEvent(new Event("click"));
  }
  assert.equal(opened, 2);
});

test("the sidebar has the page in every language", () => {
  for (const lang of ["tr", "en", "de"]) {
    setLang(lang);
    const container = new FakeElement();
    let selected;
    sidebar.renderSidebar(container, { activeTab: "about", theme: "light", logCount: 0, catalog: [], onSelectTab: (tab) => (selected = tab), onToggleTheme() {} });
    const item = container.all().find((e) => e.children.some((c) => c.textContent === t("navExtraApps")));
    item.dispatchEvent(new Event("click"));
    assert.equal(selected, "extra_apps");
  }
  setLang("en");
});
