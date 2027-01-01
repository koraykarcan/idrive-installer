import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { createServer } from "vite";

/** Just enough of a page to build the views and use their controls. */
class FakeElement extends EventTarget {
  children = [];
  style = {};
  attributes = {};
  constructor(tag, text = "") {
    super();
    this.tag = tag;
    this.ownText = text;
  }
  set textContent(text) {
    this.ownText = text;
    this.children = [];
  }
  get textContent() {
    return this.ownText + this.children.map((c) => c.textContent).join("\n");
  }
  setAttribute(name, value) {
    this.attributes[name] = value;
  }
  appendChild(child) {
    this.children.push(child);
    return child;
  }
  replaceChildren() {
    this.children = [];
  }
  classList = { toggle() {} };
  all() {
    return [this, ...this.children.flatMap((c) => c.all())];
  }
}

let vite;
let picker;
let identify;
let unitView;
let backendText;
let setLang;
let releases = [];
/** What the Rust side answers to a download. */
let downloaded;

before(async () => {
  globalThis.document = {
    documentElement: {},
    createElement: (tag) => new FakeElement(tag),
    createTextNode: (text) => new FakeElement("#text", text),
  };
  globalThis.window = {
    __TAURI_INTERNALS__: {
      invoke: async (command) => (command === "download_release_cmd" ? downloaded : { releases, offline: false }),
    },
  };
  vite = await createServer({
    configFile: false,
    logLevel: "error",
    server: { middlewareMode: true, ws: false, watch: null },
    optimizeDeps: { noDiscovery: true },
  });
  picker = await vite.ssrLoadModule("/src/components/releasePicker.ts");
  identify = await vite.ssrLoadModule("/src/views/identifyView.ts");
  unitView = await vite.ssrLoadModule("/src/views/unitView.ts");
  ({ backendText } = await vite.ssrLoadModule("/src/backendText.ts"));
  ({ setLang } = await vite.ssrLoadModule("/src/i18n.ts"));
});

after(() => vite.close());

const EVO_IDRIVE4 =
  "This is an NBT EVO without iDrive 5 or 6 software (likely iDrive 4, software 001.xxx). " +
  "iDrive 4 has a page of its own here: NBT EVO iDrive 4. If the head unit was only just switched on, wait 2 minutes and check again. " +
  "Nothing was written.";

test("refreshing keeps the pre-release box as the user set it", async () => {
  const pkg = (id) => ({ id, name: id, repo: "", license: "", features: ["carplay"] });
  const packages = [pkg("one"), pkg("two")];
  releases = [
    {
      package_id: "one", tag_name: "v1.0.0-rc.1", name: "", channel: "prerelease", recommended: true,
      published_at: "", notes: "", html_url: "", cached_locally: false, cached_path: null,
      asset: { name: "a.zip", download_url: "", size: 1, sha256: null },
    },
  ];
  const state = picker.createReleasePickerState("one");
  const rerender = () => {};
  const load = () => picker.loadReleasesForState(state, { forceRefresh: true, rerender });
  const page = () => picker.renderReleasePickerCard(state, { title: "", packages, rerender }).card.all();

  await load();
  assert.equal(state.includePrerelease, true, "ticked for the recommended pre-release");

  const box = page().filter((e) => e.attributes.type === "checkbox")[2];
  box.checked = false;
  box.dispatchEvent(new Event("change"));
  await load();
  assert.equal(state.includePrerelease, false, "the user's choice stays");

  const otherPackage = page().find((e) => e.className === "pkg-tab");
  otherPackage.dispatchEvent(new Event("click"));
  assert.equal(state.selectedPackageId, "two");
  await load();
  assert.equal(state.includePrerelease, true, "another package starts fresh");
});

test("only a file with a published digest is called verified", async () => {
  setLang("en");
  const release = (tag_name, sha256) => ({
    package_id: "one", tag_name, name: "", channel: "stable", recommended: false, published_at: "", notes: "",
    html_url: "", cached_locally: true, cached_path: null, asset: { name: "a.zip", download_url: "https://x", size: 1, sha256 },
  });
  const state = picker.createReleasePickerState("one");
  state.releases = [release("v2", "ab"), release("v1", null)];
  let done;
  const show = () => picker.renderReleasePickerCard(state, { title: "", packages: [], rerender: () => done?.() }).card;
  const rows = show().all().filter((e) => e.className?.startsWith("list-row") && !e.className.startsWith("list-row-"));
  assert.deepEqual(rows.map((r) => r.textContent.includes("Not verified")), [false, true]);
  assert.ok(rows.every((r) => r.textContent.includes("Cached offline")));

  for (const [verified, says] of [[true, /SHA-256 verified/], [false, /ready but not verified/]]) {
    downloaded = { path: "/x", verified };
    const finished = new Promise((resolve) => (done = () => state.downloadingTag === null && resolve()));
    show().all().find((e) => e.textContent === "Pre-download (For Offline Use)" && e.tag === "button").dispatchEvent(new Event("click"));
    await finished;
    assert.match(state.downloadMessage, says);
  }
});

test("the identify page says why an NBT EVO without a known iDrive does not fit", () => {
  setLang("en");
  const state = identify.createIdentifyViewState();
  state.probe = { detected_unit: null, matches_expected: false, os_info: "QNX hu-jacinto", warnings: [EVO_IDRIVE4] };
  state.connection = {};
  const container = new FakeElement("div");
  identify.renderIdentifyView(container, state, {}, () => {});
  const banner = container.all().find((e) => e.className === "banner banner-danger");
  assert.ok(banner.textContent.includes("not supported"));
  assert.ok(banner.textContent.includes(EVO_IDRIVE4));
});

test("a map of an NBT EVO leads to both of its pages", () => {
  setLang("en");
  const opened = [];
  const show = (versionText) => {
    const container = new FakeElement("div");
    const state = { ...identify.createIdentifyViewState(), versionText };
    identify.renderIdentifyView(container, state, { onOpenUnit: (unit) => opened.push(unit) }, () => {});
    return container.all().find((e) => e.className === "banner banner-success").all().filter((e) => e.tag === "button");
  };
  for (const button of show("Road Map EUROPE Evo 2022-1")) button.dispatchEvent(new Event("click"));
  assert.deepEqual(opened, ["nbtevo", "nbtevo_id4"]);
  assert.equal(show("Road Map EUROPE Next 2022-1").length, 1);
});

/** A device on the cable, seen by a search through a gateway. */
const device = (ip, source, port22, port31) => ({
  ip, source, gateway_ip: "169.254.30.1", vin: null, svk_swfl: [],
  ssh_ports_open: [[22, port22], [31, port31]].filter(([, state]) => state === "ssh").map(([port]) => port),
  ports: [{ port: 22, state: port22 }, { port: 31, state: port31 }],
});
const GATEWAY = device("169.254.30.1", "HSFZ Gateway", "refused", "refused");

const NAV = { onIdentify() {}, onOpenGuide() {}, onOpenSshHelp() {}, onOpenUnit() {} };

test("both pages tell where the way to the head unit ends", () => {
  setLang("en");
  const closed = device("169.254.199.99", "Default ENET", "refused", "not_ssh");
  const cases = [
    [{ state: "no_adapter", units: [] }, "No cable connection to a car was found", []],
    [{ state: "no_answer", units: [] }, "the car did not answer", []],
    [{ state: "gateway_only", units: [GATEWAY] }, "But the head unit did not answer", []],
    [{ state: "ssh_closed", units: [GATEWAY, closed] }, "It may be your head unit or another device", ["169.254.199.99"]],
  ];
  for (const [discovery, says, offered] of cases) {
    const identifyPage = new FakeElement("div");
    const state = { ...identify.createIdentifyViewState(), discovery };
    identify.renderIdentifyView(identifyPage, state, NAV, () => {});
    const unitPage = new FakeElement("div");
    const unit = { ...unitView.createUnitViewState("nbt", "one"), discovery };
    unitView.renderUnitView(unitPage, unit, [], NAV, () => {});
    for (const page of [identifyPage, unitPage]) {
      const banners = page.all().filter((e) => e.className === "banner banner-warn" && e.textContent.includes(says));
      assert.equal(banners.length, 1, discovery.state);
      for (const u of discovery.units) assert.ok(page.textContent.includes(u.ip), u.ip);
    }
    const rows = unitPage.all().filter((e) => e.className?.split(" ").includes("list-row"));
    const selectable = rows.filter((r) => r.all().some((e) => e.tag === "button"));
    assert.deepEqual(selectable.map((r) => r.all().find((e) => e.className === "list-row-title mono").textContent), offered);
  }
});

test("a found head unit counts, its gateway does not", () => {
  setLang("en");
  const ready = device("169.254.199.99", "ARP Neighbor", "refused", "ssh");
  const page = new FakeElement("div");
  const state = { ...unitView.createUnitViewState("nbt", "one"), discovery: { state: "ready", units: [GATEWAY, ready] } };
  unitView.renderUnitView(page, state, [], NAV, () => {});
  assert.ok(page.textContent.includes("1 device(s) answered with SSH"));
  assert.ok(page.textContent.includes("Port 22: closed • Port 31: SSH answers"));
});

test("head unit messages reach Turkish users in Turkish", () => {
  setLang("tr");
  const cases = [
    [EVO_IDRIVE4, /iDrive 5 veya 6 yazılımı olmayan bir NBT EVO/],
    [
      "Could not tell yet whether this is an NBT or an NBT EVO (node hu-jacinto: no hu-intel and no hu-omap board seen). " +
        "Wait until iDrive has fully started (about 2 minutes after ignition) and try again. Nothing was written.",
      /henüz anlaşılamadı \(hu-jacinto: hu-intel ve hu-omap kartı görülmedi\)\. iDrive tamamen açılana/,
    ],
    [
      "Could not read from the head unit which CarPlay Advanced Settings is installed (exit 1). Try again. Nothing was changed.",
      /üniteden okunamadı \(çıkış kodu 1\)/,
    ],
    [
      "The head unit has a record of CarPlay Advanced Settings, but its version cannot be read. " +
        "It is not clear which release can remove it completely. Nothing was changed.",
      /kaydı var, ancak sürümü okunamıyor/,
    ],
  ];
  for (const [message, turkish] of cases) assert.match(backendText(message), turkish);
  setLang("en");
});

test("head unit messages reach German users in German", () => {
  setLang("de");
  const messages = [
    EVO_IDRIVE4,
    "Could not tell yet whether this is an NBT or an NBT EVO (node hu-jacinto: no hu-intel and no hu-omap board seen). " +
      "Wait until iDrive has fully started (about 2 minutes after ignition) and try again. Nothing was written.",
    "Could not read from the head unit which CarPlay Advanced Settings is installed (exit 1). Try again. Nothing was changed.",
    "The head unit has a record of CarPlay Advanced Settings, but its version cannot be read. " +
      "It is not clear which release can remove it completely. Nothing was changed.",
  ];
  for (const message of messages) assert.notEqual(backendText(message), message, message);
  setLang("en");
});

test("an error of saving the logs reaches Turkish users in Turkish", async () => {
  const logs = await vite.ssrLoadModule("/src/views/logsView.ts");
  const invoke = window.__TAURI_INTERNALS__.invoke;
  let button;
  window.__TAURI_INTERNALS__.invoke = async (command) => {
    if (command === "plugin:dialog|save") return "/tmp/x.log";
    // It takes a moment, and a second click must not start it again.
    assert.ok(button.disabled);
    throw "Failed to save logs to /tmp/x.log: No space left on device (os error 28)";
  };
  try {
    setLang("tr");
    const page = new FakeElement("div");
    const state = logs.createLogsViewState();
    await new Promise((done) => {
      const render = () => logs.renderLogsView(page, [], state, () => {}, done);
      render();
      button = page.all().find((e) => e.className === "btn btn-primary");
      button.dispatchEvent(new Event("click"));
    });
    assert.ok(!button.disabled);
    logs.renderLogsView(page, [], state, () => {}, () => {});
    const banner = page.all().find((e) => e.className === "banner banner-danger");
    assert.match(banner.textContent, /^Kayıtlar kaydedilemedi \(\/tmp\/x\.log\): /);
  } finally {
    window.__TAURI_INTERNALS__.invoke = invoke;
    setLang("en");
  }
});

test("every link of the about page leads to the project and may be opened", async () => {
  const about = await vite.ssrLoadModule("/src/views/aboutView.ts");
  const invoke = window.__TAURI_INTERNALS__.invoke;
  const opened = [];
  window.__TAURI_INTERNALS__.invoke = async (_, args) => void opened.push(args.url);
  try {
    const page = new FakeElement("div");
    about.renderAboutView(page, null, about.createAboutViewState(), () => {});
    const cards = page.all().filter((e) => e.className === "credit-card");
    for (const card of cards) {
      const before = opened.length;
      const link = card.all().find((e) => e.tag === "button");
      link.dispatchEvent(new Event("click"));
      await new Promise((done) => setTimeout(done));
      assert.equal(opened.length, before + 1, `refused: ${card.textContent}`);
      const github = opened.at(-1).startsWith("https://github.com/");
      assert.equal(link.textContent, github ? "Open on GitHub" : "Open website");
    }
    assert.ok(cards.length > 5 && opened.includes("https://ssh.bavarian-aa.uk/"), opened.join("\n"));
    // An account with the same name that has nothing to do with the program.
    assert.ok(!opened.some((url) => url.includes("BavarianCoding")));
  } finally {
    window.__TAURI_INTERNALS__.invoke = invoke;
  }
});

test("the errors of an app update are shown in the language of the app", async () => {
  const about = await vite.ssrLoadModule("/src/views/aboutView.ts");
  const invoke = window.__TAURI_INTERNALS__.invoke;
  let error;
  window.__TAURI_INTERNALS__.invoke = async () => Promise.reject(error);
  setLang("tr");
  try {
    for (const [change, english, shown] of [
      [{}, "GitHub answered HTTP 502 Bad Gateway to the update check.", /\(GitHub güncelleme denetimine yanıt vermedi/],
      [{ update: { version: "9.9.9" } }, "Update failed: Authentication failed or was cancelled", /^Güncelleme kurulmadı: yönetici izni/],
      [{ installedReadyToRelaunch: true }, "process.restart not allowed", /^Uygulama yeniden başlatılamadı\. .*\(process\.restart not allowed\)$/],
    ]) {
      error = english;
      const page = new FakeElement("div");
      const state = { ...about.createAboutViewState(), ...change };
      const render = () => {
        page.replaceChildren();
        about.renderAboutView(page, null, state, render);
      };
      render();
      const actions = page.all().find((e) => e.className === "btn-row");
      actions.children.at(-1).dispatchEvent(new Event("click"));
      await new Promise((done) => setTimeout(done, 10));
      const banner = page.all().find((e) => e.className === "banner banner-warn");
      assert.match(banner.textContent, shown, english);
    }
  } finally {
    window.__TAURI_INTERNALS__.invoke = invoke;
    setLang("en");
  }
});
