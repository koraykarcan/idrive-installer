import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { createServer } from "vite";

// These modules import each other without file extensions, so Vite has to load them.
let server;
let backendText;
let isHostKeyMismatchError;

before(async () => {
  globalThis.localStorage = { getItem: () => "tr", setItem: () => {} };
  server = await createServer({
    server: { middlewareMode: true, hmr: false, ws: false },
    appType: "custom",
    logLevel: "error",
  });
  ({ backendText } = await server.ssrLoadModule("/src/backendText.ts"));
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
  ["The link dropped while the head unit was removing Android Auto (x). It finishes by itself: wait 2 minutes, then check the unit.", "Ünite işlemi yaparken bağlantı kesildi."],
  ["Not restarted: this is not the selected head unit (expected Nbt, detected unknown). If iDrive is still starting, wait 2 minutes and try again.", "Yeniden başlatılmadı: bağlı ünite seçilen ünite değil (seçilen: Nbt, bulunan: unknown)."],
  ["CIC HIGH has no SSH.", "CIC HIGH ünitesinde SSH yok."],
  ["Expected QNX on NBT EVO, but detected 'Linux' (entrynav). Nothing was written.", "Bağlı ünite NBT EVO değil (bulunan sistem: Linux, entrynav)."],
  ["This is an NBT EVO without iDrive 5 or 6 software (likely iDrive 4, software 001.xxx). NBT EVO packages require iDrive 5 or 6. Nothing was written.", "Bu NBT EVO'da iDrive 5 veya 6 yazılımı yok"],
  ["Could not tell yet whether this is an NBT or an NBT EVO (node hu-jacinto: no hu-intel and no hu-omap board seen). Wait until iDrive has fully started (about 2 minutes after ignition) and try again. Nothing was written.", "Ünitenin NBT mi NBT EVO mu olduğu henüz anlaşılamadı."],
  ["Unexpected NBT EVO board 'hu-x' (HMI folder found). Nothing was written.", "Beklenmeyen NBT EVO kartı: hu-x."],
  ["Could not locate iDrive 5/6 HMI folder on QNX node 'hu'. Nothing was written.", "Ünitede iDrive 5/6 klasörü bulunamadı (hu)."],
];

test("restart and SSH messages are shown in Turkish", () => {
  for (const [english, turkish] of cases) {
    const shown = backendText(english);
    assert.ok(shown.startsWith(turkish), `${english}\n-> ${shown}`);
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
