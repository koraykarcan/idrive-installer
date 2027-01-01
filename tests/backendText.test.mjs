import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { createServer } from "vite";

// These modules import each other without file extensions, so Vite has to load them.
let server;
let backendText;
let TURKISH;
let GERMAN;
let isHostKeyMismatchError;
let setLang;

before(async () => {
  globalThis.localStorage = { getItem: () => "tr", setItem: () => {} };
  globalThis.document = { documentElement: {} };
  server = await createServer({
    server: { middlewareMode: true, hmr: false, ws: false },
    appType: "custom",
    logLevel: "error",
  });
  ({ backendText, TURKISH, GERMAN } = await server.ssrLoadModule("/src/backendText.ts"));
  ({ isHostKeyMismatchError } = await server.ssrLoadModule("/src/views/unitView.ts"));
  ({ setLang } = await server.ssrLoadModule("/src/i18n.ts"));
});

after(() => server?.close());

const HOST_KEY_MISMATCH =
  "HOST_KEY_MISMATCH: expected SHA256:abc, head unit presented SHA256:def. Aborted before sending password.";

// The English texts are the ones in src-tauri/src.
const cases = [
  [
    "No HSFZ gateway found. Hold the head unit power button for ~30 seconds to restart manually. If the button does nothing, lock the car, keep the key away for 10 to 30 minutes, then switch the ignition on.",
    "Araç ağ geçidi bulunamadı. Üniteyi elle yeniden başlatmak için güç düğmesini yaklaşık 30 saniye basılı tutun. Düğme işe yaramazsa arabayı kilitleyin, anahtarı 10 ile 30 dakika uzakta tutun, sonra kontağı açın.",
  ],
  [
    "NBT package 2026.12.20 uploaded and verified. Reboot the head unit: it installs the package at its next start. After an update, plug the phone in, hold BACK and tick the phone once under OPTION > Settings > Connections.",
    "NBT paketi 2026.12.20 yüklendi ve doğrulandı. Üniteyi yeniden başlatın: paket bir sonraki açılışta kurulur. Güncellemeden sonra telefonu takın, CarPlay / Android Auto ekranı açılana kadar BACK düğmesini basılı tutun, sonra OPTION > Settings > Connections altında telefonu bir kez işaretleyin.",
  ],
  [
    "Wrote and verified NBT_SSH.BIN on /Volumes/MY.STICK. Eject safely, insert in the NBT USB port, and run iDrive > Settings > Software Update (an error at the end is normal). Leave the stick in for 10 minutes with the ignition on, then restart the head unit with the stick still in: SSH opens on port 31. One owner needed 30 minutes, and some NBT software does not take the stick.",
    "NBT_SSH.BIN dosyası /Volumes/MY.STICK belleğine yazıldı ve doğrulandı. Belleği güvenle çıkarıp NBT'nin USB girişine takın, iDrive > Ayarlar > Yazılım güncelleme'yi açın (sonunda hata çıkması normaldir). Kontak açıkken belleği 10 dakika takılı bırakın, sonra bellek takılıyken üniteyi yeniden başlatın: SSH 31 numaralı portta açılır. Bir araç sahibinde 30 dakika gerekti, bazı NBT yazılımları ise belleği kabul etmiyor.",
  ],
  ["NBT EVO iDrive 4 CarPlay/AA detected", "NBT EVO iDrive 4 CarPlay/AA bulundu"],
  [
    "The project has not listed this head unit software yet: NBTevo_Z99999X. The package may not work on it. Install it only if you accept that.",
    "Proje bu ünite yazılımını henüz listelemedi: NBTevo_Z99999X.",
  ],
  [
    "The data disk of the head unit (/fs/sda1) is full: 1000 KB are free, 2025 KB are needed. Nothing was changed. Trips that the navigation has recorded can fill it. Read \"A full disk\" in INSTALL.md on the project's page before you delete anything there.",
    "Ünitenin veri diski (/fs/sda1) dolu: 1000 KB boş, 2025 KB gerekli.",
  ],
  [
    "The installation is not complete (exit 1: Resource busy). Do not restart the head unit. Install again.",
    "Kurulum tamamlanmadı (exit 1: Resource busy). Üniteyi yeniden başlatmayın, paketi yeniden kurun.",
  ],
  [
    "Apple CarPlay and Android Auto for iDrive 4 installed (1.7.4 beta). All files were read back and are the same. Restart the head unit.",
    "iDrive 4 için Apple CarPlay ve Android Auto kuruldu (1.7.4 beta).",
  ],
  [
    "Not restarted: the package on the head unit did not allow it (stop failed: no reboot). Wait a few minutes, then try again. If it says the same again, hold the head unit power button for about 30 seconds.",
    "Yeniden başlatılmadı: ünitedeki paket izin vermedi (stop failed: no reboot).",
  ],
  [
    "This app lost contact with the head unit while changing it (The installation is not complete (exit 1). Do not restart the head unit. Install again.). The last step may still be running there: keep the ignition on for 5 minutes, then check the unit and try again.",
    "Kurulum tamamlanmadı, çünkü ünitede değişiklik yapılırken bağlantı koptu (exit 1). Üniteyi yeniden başlatmayın.",
  ],
  ["Not restarted: the head unit did not say whether a software update of the car is running. Wait a few minutes, then try again. If no update is running, hold the head unit power button for about 30 seconds. (SSH login timed out)", "Yeniden başlatılmadı: ünite, araçta yazılım güncellemesi sürüp sürmediğini bildirmedi."],
  ["Not removed: the car's own hotspot settings are not back, and the part of the package that does this is missing. Install the package again, then remove it.", "Kaldırılmadı: arabanın kendi Wi-Fi ayarları geri konmadı"],
  ["The head unit did not say whether it restarts. Wait 3 minutes. If it did not restart by then, try again.", "Ünite yeniden başlayıp başlamadığını bildirmedi."],
  ["The files for USB Wi-Fi adapters were left out, as chosen in the project's own installer. To get them, remove the package and install it again.", "USB Wi-Fi adaptörlerinin dosyaları, projenin kendi kurulum aracında seçildiği gibi kurulmadı."],
  ["Not restarted: a software update of the car is running. Let it finish, and do not switch the head unit off meanwhile.", "Yeniden başlatılmadı: araçta yazılım güncellemesi sürüyor."],
  ["Payload damaged: the iDrive 4 package has an empty NbtAad4/NbtAad4.xml. Nothing was sent to the car.", "iDrive 4 paketi bozuk (has an empty NbtAad4/NbtAad4.xml)."],
  ["The iDrive 4 software of this NBT EVO was not found. If the head unit was only just switched on, wait 2 minutes and check again. Nothing was written.", "Bu NBT EVO'nun iDrive 4 yazılımı bulunamadı."],
  ["The data folder of iDrive 4 is not there. If the head unit was only just switched on, wait 2 minutes and try again. Nothing was changed.", "iDrive 4'ün veri klasörü bulunamadı."],
  ["No license stated", "Lisans belirtilmemiş"],
  ["Freeware, non-commercial", "Ücretsiz, ticari olmayan kullanım için"],
  ["GPL-3.0-or-later, parts PolyForm Noncommercial 1.0.0", "GPL-3.0-or-later, bazı bölümleri PolyForm Noncommercial 1.0.0"],
  [
    "No license for the whole project; parts GPL-3.0 and PolyForm Noncommercial 1.0.0",
    "Projenin tümü için lisans belirtilmemiş; bölümleri GPL-3.0 ve PolyForm Noncommercial 1.0.0",
  ],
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
  ["This is an NBT EVO without iDrive 5 or 6 software (likely iDrive 4, software 001.xxx). iDrive 4 has a page of its own here: NBT EVO iDrive 4. If the head unit was only just switched on, wait 2 minutes and check again. Nothing was written.", "Bu, iDrive 5 veya 6 yazılımı olmayan bir NBT EVO (büyük olasılıkla iDrive 4, yazılım 001.xxx). iDrive 4 için programda ayrı bir sayfa var: NBT EVO iDrive 4. Ünite yeni açıldıysa 2 dakika bekleyip yeniden kontrol edin. Hiçbir şey yazılmadı."],
  ["Could not tell yet whether this is an NBT or an NBT EVO (node hu-jacinto: no hu-intel and no hu-omap board seen). Wait until iDrive has fully started (about 2 minutes after ignition) and try again. Nothing was written.", "Ünitenin NBT mi NBT EVO mu olduğu henüz anlaşılamadı (hu-jacinto: hu-intel ve hu-omap kartı görülmedi). iDrive tamamen açılana kadar bekleyin (kontak açıldıktan sonra yaklaşık 2 dakika) ve yeniden deneyin. Hiçbir şey yazılmadı."],
  ["This is an NBT, but the board that answers over SSH has no HMI data folder (/var/opt/hmi/data/rw). If iDrive is still starting, wait 2 minutes and try again. Nothing was changed.", "Bu bir NBT, ancak SSH üzerinden yanıt veren kartta HMI veri klasörü (/var/opt/hmi/data/rw) yok. iDrive hâlâ açılıyorsa 2 dakika bekleyip tekrar deneyin. Hiçbir şey değiştirilmedi."],
  ["Could not read the head unit's CarPlay library (Timed out downloading /opt/x.so). Nothing was written.", "Ünitenin CarPlay kütüphanesi okunamadı (Timed out downloading /opt/x.so). Hiçbir şey yazılmadı."],
  ["The downloaded file carplay-1.0.zip is damaged: its SHA-256 is not the one from the download. It was not used. Connect to the internet, refresh the releases and download it again.", "İndirilen carplay-1.0.zip dosyası bozulmuş: SHA-256 değeri indirildiği zamankiyle aynı değil. Dosya kullanılmadı."],
  ["The copy of /tmp/x on the head unit is not the same as the original (4 of 5 bytes).", "Üniteye yazılan /tmp/x dosyası aslıyla aynı değil (5 bayttan 4 bayt okundu)."],
  ["EntryNav2 Android Auto detected", "EntryNav2 Android Auto bulundu"],
  ["EntryNav2 Apple CarPlay detected", "EntryNav2 Apple CarPlay bulundu"],
  ["EntryNav2 Apple CarPlay and Android Auto detected", "EntryNav2 Apple CarPlay ve Android Auto bulundu"],
  ["NBT CarPlay/AA detected", "NBT CarPlay/AA bulundu"],
  ["NBT-AAD detected", "NBT-AAD bulundu"],
  ["Unexpected NBT EVO board 'hu-x' (HMI folder found). Nothing was written.", "Beklenmeyen NBT EVO kartı: hu-x."],
  ["Could not locate iDrive 5/6 HMI folder on QNX node 'hu'. Nothing was written.", "Ünitede iDrive 5/6 klasörü bulunamadı (hu)."],
  ["The upload did not finish: this app lost contact with the head unit (SSH command timed out after 20s). Nothing was installed: the head unit ignores an incomplete upload. Keep the ignition on for 5 minutes, then start the installation again: it sends only the missing files.", "Yükleme tamamlanmadı: üniteyle bağlantı koptu (SSH command timed out after 20s)."],
  [`The upload did not finish: after the connection was lost, another head unit answered (${HOST_KEY_MISMATCH}). Nothing was written to that one, and nothing was installed. Connect the right head unit and keep its ignition on for 5 minutes, then start the installation again.`, `Yükleme tamamlanmadı: bağlantı koptuktan sonra başka bir ünite yanıt verdi (${HOST_KEY_MISMATCH}). O üniteye hiçbir şey yazılmadı ve hiçbir şey kurulmadı. Doğru üniteyi bağlayın ve kontağını 5 dakika açık tutun, sonra kurulumu yeniden başlatın.`],
  ["Android Auto install stopped: nbt-aad did not copy (storage full?). Nothing was changed.", "Android Auto kurulumu durdu: nbt-aad kopyalanamadı (bellek dolu olabilir)."],
  ["Android Auto install stopped: nbt-aad could not be compared with its copy (the head unit has neither cksum nor cmp). Nothing was changed.", "Android Auto kurulumu durdu: nbt-aad dosyasının doğru kopyalandığı kontrol edilemedi"],
  ["Android Auto install stopped: nbt-aad could not be compared with its copy (read error). Nothing was changed.", "Android Auto kurulumu durdu: nbt-aad dosyasının doğru kopyalandığı kontrol edilemedi, çünkü ünite dosyayı veya kopyasını okuyamadı."],
  // The update of this app. What stands after "failed: " is from tauri-plugin-updater and minisign-verify.
  ["Check for updates first.", "Önce güncellemeleri denetleyin."],
  ["Invalid update address http://x: relative URL without a base", "Güncelleme adresi geçersiz (http://x): "],
  ["GitHub answered HTTP 502 Bad Gateway to the update check.", "GitHub güncelleme denetimine yanıt vermedi (HTTP 502 Bad Gateway)."],
  ["Invalid GitHub API response for koraykarcan/idrive-installer: EOF while parsing a value", "GitHub'ın koraykarcan/idrive-installer için verdiği yanıt okunamadı: "],
  ["Update check failed: Could not fetch a valid release JSON from the remote", "Güncelleme bilgisi okunamadı. "],
  ["Update check failed: None of the fallback platforms `[\"linux-x86_64-rpm\"]` were found in the response `platforms` object", "Yeni sürümde bu bilgisayar için bir dosya yok."],
  ["Update check failed: the platform `windows-aarch64` was not found in the response `platforms` object", "Yeni sürümde bu bilgisayar için bir dosya yok."],
  ["Update check failed: Unsupported OS, expected one of `linux`, `darwin` or `windows`.", "Güncellemeler denetlenemedi: Unsupported OS"],
  ["Update failed: The signature verification failed", "Güncelleme kurulmadı: imzası doğrulanamadı."],
  ["Update failed: The signature was created with a different key than the one provided", "Güncelleme kurulmadı: imzası doğrulanamadı."],
  ["Update failed: The update was signed for version 1.0.0 but the update endpoint announced version 1.0.1. The endpoint response may have been tampered with to force installing a different release.", "Güncelleme kurulmadı: imzası doğrulanamadı."],
  ["Update failed: `Download request failed with status: 404 Not Found`", "Güncelleme indirilemedi (404 Not Found)."],
  ["Update failed: error sending request for url (https://github.com/x)", "Güncelleme indirilemedi."],
  ["Update failed: error decoding response body", "Güncelleme indirilemedi."],
  ["Update failed: request or response body error", "Güncelleme indirilemedi."],
  ["Update failed: Authentication failed or was cancelled", "Güncelleme kurulmadı: yönetici izni verilmedi."],
  ["Update failed: Failed to install .deb package", "Güncelleme kurulamadı: sistem paketi kuramadı."],
  ["Update failed: Failed to install package", "Güncelleme kurulamadı: sistem paketi kuramadı."],
  ["Update failed: failed to install the update and to restore the previous app, which was left at /tmp/x/app", "Güncelleme kurulamadı ve eski uygulama yerine geri konamadı. Eski uygulama şurada: /tmp/x/app"],
  ["Update failed: Permission denied (os error 13)", "Güncelleme kurulamadı: Permission denied (os error 13)"],
  ["is a link to another place", "başka bir yere giden bir kısayol, okunmadı"],
  ["The upload did not finish: 2 of 46 files are not complete on the head unit. Nothing was installed. Start the installation again: it sends only the missing files.", "Yükleme tamamlanmadı: ünitede 46 dosyadan 2 tanesi eksik veya hatalı. Hiçbir şey kurulmadı. Kurulumu yeniden başlatın: yalnızca eksik dosyalar gönderilir."],
  ["The upload did not finish: 2 of 46 files are not complete on the head unit. Nothing was installed. Keep the ignition on for 5 minutes, then start the installation again: it sends only the missing files.", "Yükleme tamamlanmadı: ünitede 46 dosyadan 2 tanesi eksik veya hatalı. Hiçbir şey kurulmadı. Kontağı 5 dakika açık tutun, sonra kurulumu yeniden başlatın: yalnızca eksik dosyalar gönderilir."],
  ["NBT-Evo SSH Unlocker started. In its window press Detect, then Test. Go on only if Test finds the head unit in its normal state. The 007.xxx software is no guarantee: some owners had a black screen. If that happens, do not unlock or revert again: press Test, then Exit transport mode.", "NBT-Evo SSH Unlocker başlatıldı."],
  ["SSH was not made permanent (SYS_DEBUG is 0 after the change). Nothing was stored. Wait 5 minutes, restart the head unit with the USB stick still in, then try again.", "SSH kalıcı yapılmadı (SYS_DEBUG is 0 after the change). Hiçbir şey kaydedilmedi."],
  ["It is not known whether the head unit has stored the setting for permanent SSH (SSH command timed out after 60s). Leave the ignition on for 5 minutes, restart the head unit with the USB stick still in, then try again: that shows what is stored.", "Ünitenin kalıcı SSH ayarını kaydedip kaydetmediği bilinmiyor (SSH command timed out after 60s)."],
  ["The setting for permanent SSH is there already (SYS_DEBUG = 1). Nothing was changed.", "Kalıcı SSH ayarı zaten var (SYS_DEBUG = 1)."],
  ["It is not known whether /var/opt/sys/srm.cfg was renamed: the head unit gave no clear answer after that. Wait 2 minutes, then check the head unit again.", "/var/opt/sys/srm.cfg dosyasının adının değişip değişmediği bilinmiyor"],
  ["Refused: /var/opt/sys/srm.cfg.off is there already. Nothing was changed.", "Yapılmadı: /var/opt/sys/srm.cfg.off zaten var."],
  ["The head unit did not rename /var/opt/sys/srm.cfg (exit 1: Read-only file system). Nothing was changed.", "Ünite /var/opt/sys/srm.cfg dosyasının adını değiştirmedi (exit 1: Read-only file system)."],
  ["Refused saving logs through symlink: /x/a.log", "Kaydedilmedi: seçilen dosya başka bir yere giden bir kısayol (/x/a.log)."],
  ["Failed to save logs to C:\\x\\a.log: Access is denied. (os error 5)", "Kayıtlar kaydedilemedi (C:\\x\\a.log): Access is denied."],
  [
    "Not restarted: the iDriveDeck installer that this app opened is still open and may be writing to the head unit. Let it finish and press Quit on its page, then try again. If you closed its page, show it again on the Extra Apps page. If Quit does not work, end ID6AppsInstaller in Activity Monitor or Task Manager, but only when it is not working on the head unit.",
    "Yeniden başlatılmadı: bu uygulamanın açtığı iDriveDeck kurulum programı hâlâ açık",
  ],
  [
    "Not started: the iDriveDeck installer that this app opened is still open and may be writing to the head unit. Let it finish and press Quit on its page, then try again. If you closed its page, show it again on the Extra Apps page. If Quit does not work, end ID6AppsInstaller in Activity Monitor or Task Manager, but only when it is not working on the head unit.",
    "Başlatılmadı: bu uygulamanın açtığı iDriveDeck kurulum programı hâlâ açık",
  ],
  [
    "GitHub answered HTTP 403 Forbidden to the search for iDriveDeck.",
    "GitHub, iDriveDeck aramasına yanıt vermedi (HTTP 403 Forbidden).",
  ],
  [
    "GitHub has no iDriveDeck installer for this computer. Nothing was downloaded.",
    "GitHub'da bu bilgisayar için bir iDriveDeck kurulum programı yok.",
  ],
  [
    "GitHub gave an unexpected address for a.zip: https://example.com/a.zip. Nothing was downloaded.",
    "GitHub, a.zip için beklenmeyen bir adres verdi: https://example.com/a.zip.",
  ],
  [
    "GitHub gives no SHA-256 for a.zip, so the file cannot be checked. Nothing was downloaded.",
    "GitHub, a.zip için SHA-256 değeri vermiyor, bu yüzden dosya denetlenemez.",
  ],
  [
    "The iDriveDeck file does not contain x64/ID6AppsInstaller.exe. Nothing was opened.",
    "iDriveDeck dosyasının içinde x64/ID6AppsInstaller.exe yok.",
  ],
  [
    "Cannot replace the iDriveDeck installer (Access is denied. (os error 5)). It may still be open: press Quit on its page, then try again.",
    "iDriveDeck kurulum programı yenilenemedi (Access is denied. (os error 5)).",
  ],
  [
    "Failed to launch the iDriveDeck installer: Permission denied (os error 13)",
    "iDriveDeck kurulum programı açılamadı: Permission denied (os error 13)",
  ],
  [
    "The iDriveDeck installer closed right after its start. Nothing was changed on the head unit. Your system or a virus scanner may have stopped it.",
    "iDriveDeck kurulum programı açılır açılmaz kapandı.",
  ],
  [
    "The iDriveDeck installer is still open, but its page cannot be shown again (no address). If it is not working on the head unit, end ID6AppsInstaller in Activity Monitor or Task Manager.",
    "iDriveDeck kurulum programı hâlâ açık, ama sayfası yeniden gösterilemiyor (no address).",
  ],
  [
    "The iDriveDeck installer is still open. Its page was shown again in your browser.",
    "iDriveDeck kurulum programı hâlâ açık. Sayfası tarayıcınızda yeniden gösterildi.",
  ],
  [
    "The iDriveDeck installer 0.8.1 is open. Its page is in your browser. Press Quit there when you are done: until then this app does not install, remove or restart.",
    "iDriveDeck kurulum programı 0.8.1 açık.",
  ],
  [
    "SHA-256 mismatch for https://github.com/a/b.zip: expected aa11, got bb22. Download refused.",
    "İndirilen dosya kullanılmadı: SHA-256 değeri yayımlananla aynı değil (https://github.com/a/b.zip, beklenen aa11, gelen bb22).",
  ],
  [
    "Download failed for https://github.com/a/b.zip: connection closed",
    "Dosya indirilemedi (https://github.com/a/b.zip): connection closed",
  ],
  [
    "HTTP 404 Not Found while downloading https://github.com/a/b.zip",
    "Dosya indirilemedi: https://github.com/a/b.zip (HTTP 404 Not Found).",
  ],
  [
    "Not restarted: this app did not see the iDriveDeck installer end with Quit. What it started may still be running on the head unit. Keep the ignition on for 5 minutes, then try again.",
    "Yeniden başlatılmadı: uygulama, iDriveDeck kurulum programının Quit ile kapandığını görmedi.",
  ],
  [
    "Not started: this app did not see the iDriveDeck installer end with Quit. What it started may still be running on the head unit. Keep the ignition on and try again in 4 min.",
    "Başlatılmadı: uygulama, iDriveDeck kurulum programının Quit ile kapandığını görmedi. Başlattığı işlem ünitede hâlâ sürüyor olabilir. Kontağı açık tutun, 4 dakika sonra tekrar deneyin.",
  ],
  [
    "The iDriveDeck installer 0.8.1 was started, but this app does not see its page yet. If no page opens in your browser, end ID6AppsInstaller in Activity Monitor or Task Manager. While it is open, this app does not install, remove or restart.",
    "iDriveDeck kurulum programı 0.8.1 başlatıldı, ama uygulama sayfasını henüz görmüyor.",
  ],
  [
    "Failed reading response body from https://github.com/a/b.zip: error decoding response body",
    "İndirme yarıda kesildi (https://github.com/a/b.zip): error decoding response body",
  ],
  [
    "Post-install verification failed: only 11 of 12 files matched expected MD5 on flash. Do not restart the head unit; install again.",
    "Kurulum doğrulanamadı: ünitedeki 12 dosyadan yalnızca 11 tanesi doğru. Üniteyi yeniden başlatmayın, paketi yeniden kurun.",
  ],
  [
    "Post-install verification failed: 11 of 12 files matched MD5SUMS on flash. Restart the head unit and retry.",
    "Kurulum doğrulanamadı: ünitedeki 12 dosyadan 11 tanesi doğru. Üniteyi yeniden başlatıp tekrar deneyin.",
  ],
];

test("restart and SSH messages are shown in Turkish", () => {
  for (const [english, turkish] of cases) {
    const shown = backendText(english);
    assert.ok(shown.startsWith(turkish), `${english}\n-> ${shown}`);
  }
});

test("restart and SSH messages are shown in German", () => {
  setLang("de");
  try {
    for (const [english] of cases) {
      const shown = backendText(english);
      assert.notEqual(shown, english, `not translated: ${english}`);
    }
  } finally {
    setLang("tr");
  }
});

test("German texts say what to do with the cable and the BACK button", () => {
  setLang("de");
  try {
    for (const [english, german] of [
      ["Use another data cable, straight in the USB port of the car and without a hub.", /^Steck ein anderes Datenkabel direkt in den USB-Anschluss des Autos, ohne Hub\.$/],
      ["Use a short, good data cable straight in the USB port of the car, and clean the port of the iPhone. More.", /^Steck ein kurzes, gutes Datenkabel direkt in den/],
      ["NBT package 1 uploaded and verified. Reboot the head unit: more.", /halte BACK gedrückt, bis sich der CarPlay- \/ Android-Auto-Bildschirm öffnet, und hak das Telefon dann/],
      ["Post-install verification failed: only 11 of 12 files matched expected MD5 on flash. Do not restart the head unit; install again.", /nur 11 von 12 Dateien .* Starte die Headunit nicht neu/],
    ]) {
      assert.match(backendText(english), german);
    }
  } finally {
    setLang("tr");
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
  "Update check failed: ",
  "Update failed: ",
];

test("no message has two translations", () => {
  assert.ok(TURKISH.length > 40, `${TURKISH.length} patterns found`);
  assert.equal(GERMAN.length, TURKISH.length);
  for (const table of [TURKISH, GERMAN]) {
    for (const [i, [pattern]] of table.entries()) {
      const message = sampleOf(pattern);
      const matching = table.flatMap(([other], j) => (other.test(message) ? [j] : []));
      assert.equal(matching[0], i, `${pattern} is not used for: ${message}`);
      if (WITH_SPECIAL_CASES.some((start) => message.startsWith(start))) continue;
      assert.equal(matching.length, 1, `${pattern} and ${table[matching[1]]?.[0]} match: ${message}`);
    }
  }
  for (const [i, [pattern]] of TURKISH.entries()) {
    assert.equal(String(GERMAN[i][0]), String(pattern), `German pattern ${i} differs from Turkish`);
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

test("German keeps the placeholders and numbers of Turkish", () => {
  const found = (text, pattern) => (text.match(pattern) ?? []).sort();
  for (const [i, [pattern, turkish]] of TURKISH.entries()) {
    const german = GERMAN[i][1];
    // A placeholder may stand twice in one language only, so the sets are compared.
    assert.deepEqual([...new Set(found(german, /\$\d/g))], [...new Set(found(turkish, /\$\d/g))], String(pattern));
    const numbers = (text) => found(text.replace(/\$\d/g, ""), /\d+(?:\.\d+)*/g);
    assert.deepEqual(numbers(german), numbers(turkish), String(pattern));
  }
});

// [English text of src-tauri/src, what the German text has to say]
const GERMAN_WARNINGS = [
  [
    "NBT-Evo SSH Unlocker started. In its window press Detect, then Test. Go on only if Test finds the head unit in its normal state. The 007.xxx software is no guarantee: some owners had a black screen. If that happens, do not unlock or revert again: press Test, then Exit transport mode.",
    /drück auf keinen Fall noch einmal Unlock SSH oder Restore factory: drück zuerst Test, dann Exit transport mode\./,
  ],
  [
    "The project has not listed this head unit software yet: x. The package may not work on it. Install it only if you accept that.",
    /Das Paket funktioniert darauf möglicherweise nicht\./,
  ],
  [
    "Not removed: the car's own hotspot settings could not be put back. Hold the power button of the head unit for about 30 seconds to restart it, wait 2 minutes and remove the package again.",
    /ließen sich nicht wiederherstellen\. Halt die Power-Taste der Headunit etwa 30 Sekunden gedrückt, um sie neu zu starten, warte 2 Minuten/,
  ],
  [
    "Not removed: the car's own hotspot settings are not back, and the part of the package that does this is missing. Install the package again, then remove it.",
    /sind nicht wiederhergestellt, und der Teil des Pakets, der das erledigt, fehlt/,
  ],
  [
    "The operation failed and the previous state could not be restored completely. Do not restart the head unit; try again. (exit 1)",
    /Starte die Headunit nicht neu, versuch es erneut\./,
  ],
  [
    "This app lost contact with the head unit while changing it (The installation is not complete (exit 1). Do not restart the head unit. Install again.). The last step may still be running there: keep the ignition on for 5 minutes, then check the unit and try again.",
    /Starte die Headunit nicht neu\..*lass die Zündung 5 Minuten an/,
  ],
  [
    "The installation is not complete (exit 1). Do not restart the head unit. Install again.",
    /Starte die Headunit nicht neu, installiere das Paket erneut\./,
  ],
  [
    "The head unit did not rename /a as expected (exit 1). Do not restart it. Check the head unit and try again.",
    /Starte die Headunit nicht neu\./,
  ],
  [
    "Not restarted: a software update of the car is running. Let it finish, and do not switch the head unit off meanwhile.",
    /schalte die Headunit in der Zeit nicht aus\./,
  ],
];

test("German warnings say what the head unit messages say", () => {
  setLang("de");
  try {
    for (const [english, german] of GERMAN_WARNINGS) assert.match(backendText(english), german);
  } finally {
    setLang("tr");
  }
});
