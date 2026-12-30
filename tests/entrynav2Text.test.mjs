import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import ts from "typescript";

// backendText.ts imports i18n.ts, which needs the browser. Only the language is replaced here.
const source = readFileSync(new URL("../src/backendText.ts", import.meta.url), "utf8").replace(
  /^import .*$/m,
  'const getLang = () => "tr";'
);
const { backendText } = await import(
  "data:text/javascript," +
    encodeURIComponent(
      ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.ESNext } }).outputText
    )
);

const lost = "SSH connection closed before the head unit reported the result of a command";
const key = "HOST_KEY_MISMATCH: expected SHA256:a, head unit presented SHA256:b. Aborted before sending password.";

const unclear =
  "Not restarted: the head unit did not say whether it is still installing or removing a package. Wait a few minutes, then try again. If nothing changes, hold the head unit power button for about 30 seconds.";

// Messages of entrynav2.rs, entrynav2_job.rs, nbtevo.rs, own_work.rs, reboot.rs and commands.rs, and what the Turkish text must say.
const cases = [
  [`Nothing was changed on the head unit. ${lost}`, "hiçbir şey değiştirilmedi", lost],
  ["The head unit did not say what is installed. Nothing was changed.", "Hiçbir şey değiştirilmedi"],
  [
    "Could not determine free space on /. Nothing was written.",
    "boş alan (/) okunamadı",
    "Üniteye hiçbir şey yazılmadı",
  ],
  ["The installation could not be started: cp: x Nothing was changed on the head unit.", "başlatılamadı: cp: x"],
  ["The installation could not be started:  Nothing was changed on the head unit.", "başlatılamadı"],
  [
    "The removal could not be started: The head unit refused to run a command over SSH. Nothing was changed on the head unit.",
    "başlatılamadı: The head unit refused",
    "hiçbir şey değiştirilmedi",
  ],
  // Not the 2 minutes of the text for the connection alone: the next installation has to wait for 5.
  ...[lost, "Upload failed: The head unit refused to run a command over SSH (ConnectFailed).. Nothing was installed."].map((reason) => [
    `This app lost contact with the head unit while changing it (${reason}). The last step may still be running there: keep the ignition on for 5 minutes, then check the unit and try again.`,
    `bağlantı koptu (${reason}). Son adım`,
    "hâlâ sürüyor olabilir",
    "5 dakika",
  ]),
  [
    "Head unit compatibility check did not finish (exit 143). Nothing was installed. Reboot the head unit and try again.",
    "uyumluluk testi tamamlanmadı (çıkış kodu 143)",
  ],
  [
    "The connection was lost while the installation was starting. It is not known whether anything was changed. Check the head unit again before you go on.",
    "bilinmiyor",
  ],
  [
    "The operation failed. Android Auto is not complete on the head unit. Restart the head unit and try again. (cp: x)",
    "Android Auto ünitede yarım kaldı",
    "(cp: x)",
  ],
  [
    "Failed to prepare staging directory /tmp/carplay-stage: The lock /tmp/carplay-installer.lock cannot be used. Restart the head unit.",
    "hazırlanamadı (/tmp/carplay-stage)",
    "/tmp/carplay-installer.lock",
  ],
  [
    "Failed to prepare staging directory /tmp/carplay-stage: sh: write error: No space left on device\nThe lock /tmp/carplay-installer.lock cannot be written. /tmp may be full. Restart the head unit.",
    "kilidi (/tmp/carplay-installer.lock) yazılamıyor",
    "/tmp dolu olabilir",
    "hiçbir şey değiştirilmedi",
  ],
  [
    "The installation could not be started: The lock /tmp/carplay-installer.lock cannot be written. /tmp may be full. Restart the head unit. Nothing was changed on the head unit.",
    "kilidi (/tmp/carplay-installer.lock) yazılamıyor",
  ],
  [
    "Not started: this app is restarting the head unit. Nothing was changed on it. Wait 3 minutes, then try again.",
    "Başlatılmadı",
    "hiçbir şey değiştirilmedi",
    "3 dakika",
  ],
  [
    "Not started: another installation, removal or check of this app is still running. Wait until it has ended, then try again.",
    "Başlatılmadı",
    "hâlâ sürüyor",
  ],
  [
    "Not started: the SSH unlocker that this app opened is still open and can restart the head unit at any time. Let it finish and close its window, then try again.",
    "Başlatılmadı",
    "penceresini kapatın",
  ],
  [
    "Not started: this app lost contact with the head unit during an earlier installation or removal, which may still be running there. Keep the ignition on and try again in 4 min.",
    "Başlatılmadı",
    "bağlantı koptu",
    "4 dakika sonra",
  ],
  [
    "Dry run failed (exit 1): uninstall.sh: refused, nothing was changed: /var/local/data/CarPlay is a link. Nothing was changed.",
    "ünitedeki /var/local/data/CarPlay bir bağlantı",
    "hiçbir şey değiştirilmedi",
  ],
  [
    "The operation failed. Nothing was changed on the head unit. (ERROR: refused, nothing was changed: /var/local/data/CarPlay/.install-backup is a link)",
    "ünitedeki /var/local/data/CarPlay/.install-backup bir bağlantı",
  ],
  [
    "Dry run failed (exit 1): uninstall.sh: refused, nothing was changed: /var/local/data/CarPlay/.install-backup/manifest.txt is neither a file nor a folder. Nothing was changed.",
    "ünitedeki /var/local/data/CarPlay/.install-backup/manifest.txt okunamıyor ya da ne dosya ne de klasör",
    "hiçbir şey değiştirilmedi",
  ],
  [
    "The operation failed. Nothing was changed on the head unit. (ERROR: refused, nothing was changed: /var/local/data/CarPlay/.install-backup cannot be read)",
    "ünitedeki /var/local/data/CarPlay/.install-backup okunamıyor",
  ],
  [
    "The operation failed. Nothing was changed on the head unit. (ERROR: refused, nothing was changed: /var/local/data/CarPlay/carplay.conf is a folder)",
    "ünitedeki /var/local/data/CarPlay/carplay.conf bir dosya olmalı, ama bir klasör",
    "hiçbir şey değiştirilmedi",
  ],
  [
    "The operation failed. Nothing was changed on the head unit. (ERROR: refused, nothing was changed: /var/local/data/AA is not a folder)",
    "ünitedeki /var/local/data/AA bir klasör olmalı, ama değil",
    "hiçbir şey değiştirilmedi",
  ],
  [
    "Dry run failed (exit 1): uninstall.sh: refused, nothing was changed: /etc/udev is not a folder. Nothing was changed.",
    "ünitedeki /etc/udev bir klasör olmalı, ama değil",
    "hiçbir şey değiştirilmedi",
  ],
  ["SSH login timed out. The head unit is there but does not answer.", "SSH girişi zamanında tamamlanmadı", "yanıt vermiyor"],
  ["Dry run failed (exit 0): the head unit did not report its end. Nothing was changed.", "Deneme çalıştırması başarısız oldu (0)"],
  [
    "Not restarted: the head unit is still installing or removing a package. Wait a few minutes, then try again.",
    "Yeniden başlatılmadı",
    "hâlâ süren bir kurulum veya kaldırma var",
  ],
  [`${unclear} (${lost})`, "Yeniden başlatılmadı", "bildirmedi", "güç düğmesini", `(${lost})`],
  [
    `${unclear} (SSH authentication failed. Check root password (or leave empty on unlocked NBT EVO).)`,
    "Yeniden başlatılmadı",
    "root parolasını kontrol edip",
  ],
  [
    "Not restarted: what this app started on the head unit may still be running. Keep the ignition on for 5 minutes, then connect again and check.",
    "Yeniden başlatılmadı",
    "hâlâ sürüyor olabilir",
    "5 dakika",
  ],
  [
    "Not restarted: the SSH unlocker that this app opened is still open and may be writing to the head unit. Let it finish and close its window, then try again.",
    "Yeniden başlatılmadı",
    "hâlâ açık",
    "penceresini kapatın",
  ],
  [key, "Ünitenin SSH anahtarı değişmiş", "SHA256:b"],
  [
    `${key} The work that was started may still go on. Keep the ignition on for 5 minutes, then connect to the same head unit again and check.`,
    "hâlâ sürüyor olabilir",
    "SHA256:b",
  ],
];

for (const [message, ...parts] of cases) {
  test(`Turkish for "${message.slice(0, 60)}"`, () => {
    const turkish = backendText(message);
    for (const part of parts) assert.ok(turkish.includes(part), turkish);
  });
}
