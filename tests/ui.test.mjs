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
  ({ backendText } = await vite.ssrLoadModule("/src/backendText.ts"));
  ({ setLang } = await vite.ssrLoadModule("/src/i18n.ts"));
});

after(() => vite.close());

const EVO_IDRIVE4 =
  "This is an NBT EVO without iDrive 5 or 6 software (likely iDrive 4, software 001.xxx). " +
  "The NBT EVO packages need iDrive 5 or 6. If the head unit was only just switched on, wait 2 minutes and check again. " +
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

test("the identify page says that iDrive 5 or 6 is needed", () => {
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
