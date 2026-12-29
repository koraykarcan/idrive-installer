import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { createServer } from "vite";

// These modules import each other without file extensions, so Vite has to load them.
let server;
let backendText;
let TURKISH;
let isHostKeyMismatchError;

before(async () => {
  globalThis.localStorage = { getItem: () => "tr", setItem: () => {} };
  server = await createServer({
    server: { middlewareMode: true, hmr: false, ws: false },
    appType: "custom",
    logLevel: "error",
  });
  ({ backendText, TURKISH } = await server.ssrLoadModule("/src/backendText.ts"));
  ({ isHostKeyMismatchError } = await server.ssrLoadModule("/src/views/unitView.ts"));
});

after(() => server?.close());

const HOST_KEY_MISMATCH =
  "HOST_KEY_MISMATCH: expected SHA256:abc, head unit presented SHA256:def. Aborted before sending password.";

// The English texts are the ones in src-tauri/src.
const cases = [
  [HOST_KEY_MISMATCH, "Ünitenin SSH anahtarı değişmiş. Beklenen: SHA256:abc, gelen: SHA256:def."],
  ["The head unit refused to run a command over SSH.", "Ünite SSH üzerinden komut çalıştırmayı reddetti."],
  ["The head unit refused to run a command over SSH (ConnectFailed).", "Ünite SSH üzerinden komut çalıştırmayı reddetti."],
  ["The head unit gave no complete answer (exit 143). It may be starting or shutting down: wait 2 minutes and try again. Nothing was written.", "Ünite eksik yanıt verdi (çıkış kodu 143)."],
  ["Remote mkdir/cat failed (exit 1) for /tmp/x: cat: write error: No space left on device", "Dosya üniteye yazılamadı: /tmp/x (çıkış kodu 1). cat: write error: No space left on device"],
  ["Failed to open SSH channel: Channel send error", "SSH bağlantısı üzerinden komut çalıştırılamadı: Channel send error"],
  ["SSH connection closed before the head unit reported the result of a command", "Bağlantı, ünite sonucu bildirmeden kesildi."],
  ["The link dropped while the head unit was removing Android Auto (x). It finishes by itself: keep the ignition on for 5 minutes, then check the unit.", "Ünite işlemi yaparken bağlantı kesildi (x)."],
  ["The link dropped while the installer ran on the head unit (SSH command timed out after 1800s). It finishes or rolls back by itself: keep the ignition on for 5 minutes, then check the unit.", "Ünite işlemi yaparken bağlantı kesildi (SSH command timed out after 1800s). İşlem kendi kendine biter: kontağı 5 dakika açık tutun"],
  ["Not restarted: this is not the selected head unit (expected Nbt, detected unknown). If iDrive is still starting, wait 2 minutes and try again.", "Yeniden başlatılmadı: bağlı ünite seçilen ünite değil (seçilen: Nbt, bulunan: unknown)."],
  ["CIC HIGH has no SSH.", "CIC HIGH ünitesinde SSH yok."],
  ["Expected QNX on NBT EVO, but detected 'Linux' (entrynav). Nothing was written.", "Bağlı ünite NBT EVO değil (bulunan sistem: Linux, entrynav)."],
  ["This is an NBT EVO without iDrive 5 or 6 software (likely iDrive 4, software 001.xxx). The NBT EVO packages need iDrive 5 or 6. If the head unit was only just switched on, wait 2 minutes and check again. Nothing was written.", "Bu, iDrive 5 veya 6 yazılımı olmayan bir NBT EVO (büyük olasılıkla iDrive 4, yazılım 001.xxx). NBT EVO paketleri iDrive 5 veya 6 ister. Ünite yeni açıldıysa 2 dakika bekleyip yeniden kontrol edin. Hiçbir şey yazılmadı."],
  ["Could not tell yet whether this is an NBT or an NBT EVO (node hu-jacinto: no hu-intel and no hu-omap board seen). Wait until iDrive has fully started (about 2 minutes after ignition) and try again. Nothing was written.", "Ünitenin NBT mi NBT EVO mu olduğu henüz anlaşılamadı (hu-jacinto: hu-intel ve hu-omap kartı görülmedi). iDrive tamamen açılana kadar bekleyin (kontak açıldıktan sonra yaklaşık 2 dakika) ve yeniden deneyin. Hiçbir şey yazılmadı."],
  ["This is an NBT, but the board that answers over SSH has no HMI data folder (/var/opt/hmi/data/rw). If iDrive is still starting, wait 2 minutes and try again. Nothing was changed.", "Bu bir NBT, ancak SSH üzerinden yanıt veren kartta HMI veri klasörü (/var/opt/hmi/data/rw) yok. iDrive hâlâ açılıyorsa 2 dakika bekleyip tekrar deneyin. Hiçbir şey değiştirilmedi."],
  ["Could not read the head unit's CarPlay library (Timed out downloading /opt/x.so). Nothing was written.", "Ünitenin CarPlay kütüphanesi okunamadı (Timed out downloading /opt/x.so). Hiçbir şey yazılmadı."],
  ["Unexpected NBT EVO board 'hu-x' (HMI folder found). Nothing was written.", "Beklenmeyen NBT EVO kartı: hu-x."],
  ["Could not locate iDrive 5/6 HMI folder on QNX node 'hu'. Nothing was written.", "Ünitede iDrive 5/6 klasörü bulunamadı (hu)."],
  ["The upload did not finish: this app lost contact with the head unit (SSH command timed out after 20s). Nothing was installed: the head unit ignores an incomplete upload. Keep the ignition on for 5 minutes, then start the installation again: it sends only the missing files.", "Yükleme tamamlanmadı: üniteyle bağlantı koptu (SSH command timed out after 20s)."],
  [`The upload did not finish: after the connection was lost, another head unit answered (${HOST_KEY_MISMATCH}). Nothing was written to that one, and nothing was installed. Connect the right head unit, then start the installation again.`, `Yükleme tamamlanmadı: bağlantı koptuktan sonra başka bir ünite yanıt verdi (${HOST_KEY_MISMATCH}). O üniteye hiçbir şey yazılmadı`],
  ["The upload did not finish: 2 of 46 files are not complete on the head unit. Nothing was installed. Start the installation again: it sends only the missing files.", "Yükleme tamamlanmadı: ünitede 46 dosyadan 2 tanesi eksik veya hatalı."],
  ["Refused saving logs through symlink: /x/a.log", "Kaydedilmedi: seçilen dosya başka bir yere giden bir kısayol (/x/a.log)."],
  ["Failed to save logs to C:\\x\\a.log: Access is denied. (os error 5)", "Kayıtlar kaydedilemedi (C:\\x\\a.log): Access is denied."],
];

test("restart and SSH messages are shown in Turkish", () => {
  for (const [english, turkish] of cases) {
    const shown = backendText(english);
    assert.ok(shown.startsWith(turkish), `${english}\n-> ${shown}`);
  }
});

/** A message that the pattern matches, as short as it can be. */
function sampleOf(pattern) {
  const literal = [];
  let text = pattern.source
    .replace(/^\^|\$$/g, "")
    .replace(/\\([^\w\s])/g, (_, c) => String.fromCharCode(0xe000 + literal.push(c) - 1))
    .replace(/-\?/g, "")
    .replace(/\\d[+*]\??/g, "1")
    .replace(/(?:\\S|\.)[+*]\??/g, "x");
  // The first choice of every group, from the inside out.
  while (/\([^()]*\)/.test(text)) text = text.replace(/\((?:\?:)?([^()|]*)[^()]*\)\??/g, "$1");
  return text.replace(/[\ue000-\uf8ff]/g, (c) => literal[c.charCodeAt(0) - 0xe000]);
}

// Here a special case stands before the general text for the same start.
const WITH_SPECIAL_CASES = [
  "HOST_KEY_MISMATCH: ",
  "Failed to prepare staging directory ",
  "Unsupported CIC DSP image for this AAPlugin release.",
  "Android Auto installation failed.",
];

test("no message has two translations", () => {
  assert.ok(TURKISH.length > 40, `${TURKISH.length} patterns found`);
  for (const [i, [pattern]] of TURKISH.entries()) {
    const message = sampleOf(pattern);
    const matching = TURKISH.flatMap(([other], j) => (other.test(message) ? [j] : []));
    assert.equal(matching[0], i, `${pattern} is not used for: ${message}`);
    if (WITH_SPECIAL_CASES.some((start) => message.startsWith(start))) continue;
    assert.equal(matching.length, 1, `${pattern} and ${TURKISH[matching[1]]?.[0]} match: ${message}`);
  }
});

test("a changed host key is recognised in the message of the Rust side", () => {
  assert.ok(isHostKeyMismatchError(HOST_KEY_MISMATCH));
  // The text of a head unit must not look like a changed key.
  for (const other of [
    "SSH handshake timed out",
    "Remote mkdir/cat failed (exit 1) for /tmp/x: host key fingerprint tofu",
    `Installer failed (exit 1): ${HOST_KEY_MISMATCH}`,
  ]) {
    assert.ok(!isHostKeyMismatchError(other), other);
  }
});
