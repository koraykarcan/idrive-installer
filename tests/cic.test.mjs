import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { createServer } from "vite";

/** Just enough of a page to build the view and use its controls. */
class FakeElement extends EventTarget {
  children = [];
  attributes = {};
  constructor(tag, text = "") {
    super();
    this.tag = tag;
    this.textContent = text;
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
  all() {
    return [this, ...this.children.flatMap((c) => c.all())];
  }
}

let vite;
let cic;
let backendText;
let setLang;
let offered = [];
let prepared = [];

before(async () => {
  globalThis.document = {
    documentElement: {},
    createElement: (tag) => new FakeElement(tag),
    createTextNode: (text) => new FakeElement("#text", text),
  };
  globalThis.window = {
    __TAURI_INTERNALS__: {
      invoke: async (command, args) => {
        if (command === "plugin:dialog|open") {
          offered.push(args.options.filters[0].extensions);
          return "/picked";
        }
        if (command === "prepare_cic_usb_cmd") {
          prepared.push(args);
          return { success: true, message: "ready", details: [] };
        }
        return { releases: [], offline: false };
      },
    },
  };
  vite = await createServer({
    configFile: false,
    logLevel: "error",
    server: { middlewareMode: true, ws: false, watch: null },
    optimizeDeps: { noDiscovery: true },
  });
  cic = await vite.ssrLoadModule("/src/views/cicView.ts");
  ({ backendText } = await vite.ssrLoadModule("/src/backendText.ts"));
  ({ setLang } = await vite.ssrLoadModule("/src/i18n.ts"));
});

after(() => vite.close());

const pkg = (id, feature) => ({
  id, unit: "cic", features: [feature], name: id, repo: "", author: "", license: "",
});
const catalog = [pkg("cic_aa", "android_auto"), pkg("cic_carplay", "carplay")];

function page(state) {
  const container = new FakeElement("div");
  cic.renderCicView(container, state, catalog, () => {});
  return container.all();
}

/** A state whose releases and drives count as loaded, so that rendering starts nothing. */
function loadedState(packageId) {
  const state = cic.createCicViewState();
  return Object.assign(state, {
    selectedPackageId: packageId,
    releasesLoadedForPkg: packageId,
    usbLoadedOnce: true,
  });
}

const click = async (element) => {
  element.dispatchEvent(new Event("click"));
  await new Promise((resolve) => setTimeout(resolve, 0));
};

test("MFi file types are offered for CarPlay only", async () => {
  setLang("en");
  for (const [id, mfi] of [["cic_aa", false], ["cic_carplay", true]]) {
    offered = [];
    for (const browse of page(loadedState(id)).filter((e) => e.textContent === "Browse...")) await click(browse);
    const [cert, key] = offered;
    assert.equal(cert.includes("p7b"), mfi, id);
    assert.equal(key.includes("pk8"), mfi, id);
    assert.ok(cert.includes("crt") && key.includes("key"));
  }
});

test("another package starts without the chosen certificate and key", async () => {
  const state = loadedState("cic_carplay");
  Object.assign(state, { certPath: "/mfi/certificate.p7b", keyPath: "/mfi/identity.pk8" });
  await click(page(state).find((e) => e.tag === "button" && e.textContent === "Android Auto"));
  assert.equal(state.selectedPackageId, "cic_aa");
  assert.equal(state.certPath, null);
  assert.equal(state.keyPath, null);
});

test("an update of CarPlay asks for no certificate files", async () => {
  setLang("en");
  const modes = (state) =>
    page(state).filter((e) => e.attributes.name === "cic-mode").map((e) => e.attributes.value);
  assert.deepEqual(modes(loadedState("cic_aa")), ["install", "uninstall"]);

  const state = loadedState("cic_carplay");
  const drive = { id: "d", label: "", mount_point: "/usb", filesystem: "fat32", size_bytes: 1, is_fat32: true };
  const release = { tag_name: "v1", asset: { name: "a.zip", size: 1 }, channel: "stable", notes: "" };
  Object.assign(state, {
    certPath: "/mfi/certificate.p7b",
    keyPath: "/mfi/identity.pk8",
    riskAccepted: true,
    releases: [release],
    selectedReleaseTag: "v1",
    usbDrives: [drive],
    selectedUsbMount: "/usb",
  });
  assert.deepEqual(modes(state), ["install", "update", "uninstall"]);
  const browse = () => page(state).filter((e) => e.textContent === "Browse...").length;
  assert.equal(browse(), 2);
  page(state).find((e) => e.attributes.value === "update").dispatchEvent(new Event("change"));
  assert.equal(state.mode, "update");
  assert.equal(browse(), 0);

  prepared = [];
  const prepare = page(state).find((e) => e.textContent === "Prepare CIC USB Stick");
  assert.equal(prepare.disabled, false);
  await click(prepare);
  assert.deepEqual(
    [prepared[0].mode, prepared[0].certPath, prepared[0].keyPath],
    ["update", null, null]
  );

  // Android Auto has no such update.
  await click(page(state).find((e) => e.tag === "button" && e.textContent === "Android Auto"));
  assert.equal(state.mode, "install");
});

test("a privacy note stands above the logs", () => {
  const state = loadedState("cic_aa");
  state.cicLogsReport = { has_install_log: true, status_summary: "x", log_files: [["AAINSTALL.TXT", "log"]] };
  const elements = page(state);
  const note = elements.findIndex((e) => e.textContent.includes("VIN"));
  assert.ok(note >= 0 && note < elements.findIndex((e) => e.className === "notes-box"));
  state.cicLogsReport.log_files = [];
  assert.ok(!page(state).some((e) => e.textContent.includes("VIN")));
});

test("CIC reports reach Turkish users in Turkish", () => {
  setLang("tr");
  // The English texts are the ones in src-tauri/src/units/cic.rs.
  const cases = [
    ["CIC CarPlay update stick is ready at /Volumes/CIC. Safely eject it, wait for CIC to fully boot, plug it into the glovebox USB port, choose Update CarPlay with the iDrive knob, and wait for the automatic restart. The CIC keeps its certificate files and your settings. If CarPlay was never installed on this CIC, no iPhone will connect: then prepare an install stick.", /^CIC CarPlay güncelleme belleği hazır: \/Volumes\/CIC\. .*Update CarPlay'i seçin/],
    ["CIC CarPlay update stick is ready at E:\\. Safely eject it, wait for CIC to fully boot, plug it into the glovebox USB port, and wait for the automatic restart. The CIC keeps its certificate files and your settings.", /^CIC CarPlay güncelleme belleği hazır: E:\\\. .*takın ve kendiliğinden/],
    ["This CarPlay release does not show that it keeps the certificate files and settings on the CIC. Choose another release, or prepare an install stick with your certificate files. Nothing was written.", /^Bu CarPlay sürümünün .*anlaşılamadı/],
    ["Only CIC CarPlay can be updated without certificate files. Nothing was written.", /^Sertifika dosyası olmadan yalnızca CIC CarPlay/],
    ["Cannot take the old file /Volumes/CIC/MFI/identity.pk8 off the stick: Permission denied. Delete it by hand and try again.", /^Bellekteki eski dosya \(\/Volumes\/CIC\/MFI\/identity\.pk8\) kaldırılamadı: Permission denied\./],
    ["CarPlay removed. The CIC restarted and your coding remains intact.", /^CarPlay kaldırıldı\. CIC yeniden başladı/],
    ["CarPlay removed. Restart the CIC by hand: hold the volume knob for about 25 seconds.", /^CarPlay kaldırıldı\. CIC'yi elle/],
    ["CarPlay was not installed on this CIC: nothing to remove.", /^Bu CIC'de CarPlay kurulu değildi/],
    ["CarPlay was not installed on the CIC when the CIC menu last ran.", /^CIC menüsü son açıldığında CIC'de CarPlay kurulu değildi\.$/],
    ["Android Auto was not installed on the CIC when the CIC menu last ran.", /^CIC menüsü son açıldığında CIC'de Android Auto kurulu değildi\.$/],
    ["CarPlay was installed on the CIC when the CIC menu last ran.", /^CIC menüsü son açıldığında CIC'de CarPlay kuruluydu\.$/],
    ["Android Auto was installed on the CIC when the CIC menu last ran.", /^CIC menüsü son açıldığında CIC'de Android Auto kuruluydu\.$/],
    ["Android Auto was not installed on this CIC: nothing to remove.", /^Bu CIC'de Android Auto kurulu değildi/],
    ["The reports on this stick do not show whether CarPlay is installed now. Check it on the CIC.", /şu anda CarPlay kurulu mu anlaşılmıyor/],
    ["The CarPlay removal did not finish (ignition off or stick pulled too early?).", /^CarPlay kaldırma işlemi tamamlanmadı/],
    ["The Android Auto removal did not finish (ignition off or stick pulled too early?).", /^Android Auto kaldırma işlemi tamamlanmadı/],
    ["CarPlay installer did not finish (ignition off or stick pulled too early?).", /^CarPlay kurulumu tamamlanmadı/],
    ["The Android Auto installer did not finish. Plug the stick in once more or see the logs below.", /^Android Auto kurulumu tamamlanmadı/],
    ["Unsupported CIC DSP image for this AAPlugin release. The installer rolled back all changes.", /uyumlu değil\. .*geri aldı\.$/],
    ["Unsupported CIC DSP image for this AAPlugin release.", /uyumlu değil\.$/],
    ["Android Auto installation failed. The installer rolled back all changes. Remake the stick and try again.", /^Android Auto kurulamadı\. .*geri aldı\. Belleği/],
    ["Android Auto installation failed. Remake the stick and try again.", /^Android Auto kurulamadı\. Belleği/],
    ["Unsupported CIC DSP image for this AAPlugin release. The installer could not undo its changes. Plug the stick in once more so that it tries again.", /uyumlu değil\. .*geri alamadı\./],
    ["Android Auto installation failed. The installer could not undo its changes. Plug the stick in once more so that it tries again.", /^Android Auto kurulamadı\. .*geri alamadı\./],
    ["Android Auto is installed, but the CIC did not restart. Restart it by hand: hold the volume knob for about 30 seconds.", /^Android Auto kuruldu, ama .*elle yeniden başlatın/],
    ["Android Auto removed. The CIC restarted.", /^Android Auto kaldırıldı\. CIC yeniden başladı\.$/],
    ["Android Auto removed. Restart the CIC by hand: hold the volume knob for about 30 seconds.", /^Android Auto kaldırıldı\. CIC'yi elle/],
  ];
  for (const [message, turkish] of cases) assert.match(backendText(message), turkish);
  setLang("en");
});

test("CIC reports reach German users in German", () => {
  setLang("de");
  const messages = [
    "CIC CarPlay update stick is ready at /Volumes/CIC. Safely eject it, wait for CIC to fully boot, plug it into the glovebox USB port, choose Update CarPlay with the iDrive knob, and wait for the automatic restart. The CIC keeps its certificate files and your settings. If CarPlay was never installed on this CIC, no iPhone will connect: then prepare an install stick.",
    "CarPlay removed. The CIC restarted and your coding remains intact.",
    "Android Auto installation failed. Remake the stick and try again.",
    "Unsupported CIC DSP image for this AAPlugin release.",
  ];
  for (const message of messages) assert.notEqual(backendText(message), message, message);
  setLang("en");
});
