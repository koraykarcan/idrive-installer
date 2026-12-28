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

// Messages of entrynav2.rs and entrynav2_job.rs, and what the Turkish text must say.
const cases = [
  [`Nothing was changed on the head unit. ${lost}`, "hiçbir şey değiştirilmedi", lost],
  ["The head unit did not say what is installed. Nothing was changed.", "Hiçbir şey değiştirilmedi"],
  ["The installation could not be started: cp: x Nothing was changed on the head unit.", "başlatılamadı: cp: x"],
  ["The installation could not be started:  Nothing was changed on the head unit.", "başlatılamadı"],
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
