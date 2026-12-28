import { getLang } from "./i18n";

/**
 * The Rust side reports in English, which is also what goes to the log file and bug reports.
 * This gives Turkish users the messages they are most likely to meet in their own language;
 * anything not listed is shown as it came.
 */
const TURKISH: ReadonlyArray<[RegExp, string]> = [
  [/^Cannot connect to (\S+) \((.*)\)\. Check ENET.*$/s, "$1 adresine bağlanılamadı. ENET kablosunu, IP adresini ve kontağı kontrol edin. ($2)"],
  [/^SSH authentication failed\..*$/s, "SSH girişi başarısız. root parolasını kontrol edin (kilidi açılmış NBT EVO'da boş bırakın)."],
  [/^SSH handshake timed out$/, "Ünite SSH bağlantısına zamanında yanıt vermedi."],
  [/^SSH handshake failed \((.*?)\): (.*)$/s, "SSH bağlantısı kurulamadı ($1): $2"],
  [/^SSH command timed out after (\d+)s$/, "Ünite komuta $1 saniye içinde yanıt vermedi."],
  [/^HOST_KEY_MISMATCH: expected (\S+), head unit presented (\S+)\. .*$/s, "Ünitenin SSH anahtarı değişmiş. Beklenen: $1, gelen: $2. Parola gönderilmeden durduruldu."],
  [/^(?:Refused: connected unit is|Unit mismatch: expected).*$/s, "Bağlı ünite bu paketle uyuşmuyor. Ünitede hiçbir şey değiştirilmedi."],
  [/^Not enough free space on \/: (\d+) MB available, (\d+) MB required\..*$/s, "Ünitede yeterli boş alan yok: $1 MB boş, $2 MB gerekli. Hiçbir şey yazılmadı."],
  [/^Low free space on head unit: (\d+) MB available\.$/, "Ünitede boş alan az: $1 MB."],
  [/^Offline mode: package is not cached locally\.$/, "İnternet yok ve bu paket daha önce indirilmemiş."],
  [/^No HSFZ gateway found\..*$/s, "Araç ağ geçidi bulunamadı. Üniteyi elle yeniden başlatmak için güç düğmesini yaklaşık 30 saniye basılı tutun."],
  [/^No BMW HSFZ gateway found on ENET\..*$/s, "ENET üzerinde araç bulunamadı. Kabloyu takıp kontağı açın veya ağ geçidi IP adresini elle girin. Hiçbir şey indirilmedi."],
  [/^BRICK PREVENTION REFUSAL: (.*)$/s, "Üniteyi bozmamak için durduruldu: $1"],
  [/^Python 3 is required.*$/s, "Bu araç için Python 3 gerekli, ancak bilgisayarda bulunamadı."],
  [/^Reboot command sent over SSH\.$/, "Yeniden başlatma komutu gönderildi."],
  [/^Head unit accepted HSFZ hard reset via (\S+)\.$/, "Ünite yeniden başlatmayı kabul etti ($1)."],
  [/^(.+?) is already installed with identical files\.$/, "$1 zaten aynı dosyalarla kurulu."],
  [/^(.+?) installed (into slot \S+ )?and verified\. Reboot.*$/, "$1 kuruldu ve doğrulandı. Üniteyi yeniden başlatın."],
  [/^(.+?) (?:uninstalled|removed)\. Reboot the head unit now\.$/, "$1 kaldırıldı. Üniteyi şimdi yeniden başlatın."],
  [/^(?:(.+?) is not installed; |Not installed: )nothing to remove\.$/, "Kurulu değil, kaldırılacak bir şey yok."],
  [/^USB update (\S+) written and SHA-256 verified on (.+)\. Eject safely.*$/s, "$1 dosyası $2 belleğine yazıldı ve doğrulandı. Belleği güvenli çıkarın, araçta iDrive > Ayarlar > Yazılım güncelleme'yi çalıştırın."],
  [/^USB drive (.+) is not empty \(found: (.*)\)\..*$/s, "USB bellek $1 boş değil (bulunan: $2). Dosya bellekte tek başına olmalı. Hiçbir şey yazılmadı veya silinmedi."],
  [/^Refused path .*: not a currently mounted removable USB drive\.$/, "Seçilen konum takılı bir USB bellek değil. Listeyi yenileyip tekrar seçin."],
  [/^Cannot reach GitHub: (.*)$/s, "GitHub'a ulaşılamadı: $1"],
  [/^GitHub API rate limit exceeded .*$/s, "GitHub istek sınırına ulaşıldı. Birkaç dakika bekleyin veya önceden indirdiğiniz paketi kullanın."],
  [/^CarPlay was not fully removed\. Plug the recovery stick.*$/s, "CarPlay tam kaldırılamadı. Kurtarma belleğini bir kez daha takın veya başka bir USB bellek deneyin (USB 2.0, en fazla 32 GB)."],
  [/^CarPlay was not installed on this CIC: nothing to remove\.$/s, "Bu CIC'de CarPlay kurulu değildi, kaldırılacak bir şey yok."],
  [/^CarPlay removed\. The CIC restarted.*$/s, "CarPlay kaldırıldı. CIC yeniden başladı, kodlamanız duruyor."],
  [/^CarPlay removed\. Restart the CIC by hand.*$/s, "CarPlay kaldırıldı. CIC'yi elle yeniden başlatın: ses düğmesini yaklaşık 25 saniye basılı tutun."],
  [/^CarPlay removed via the CIC menu\..*$/s, "CarPlay, CIC menüsünden kaldırıldı. Kodlamanız duruyor."],
  [/^CarPlay was not fully removed via the CIC menu\..*$/s, "CarPlay, CIC menüsünden tam kaldırılamadı. CarPlay kurtarma belleğini kullanın."],
  [/^The (CarPlay|Android Auto) removal did not finish.*$/s, "$1 kaldırma işlemi tamamlanmadı. Kontak kapanmış veya bellek erken çıkarılmış olabilir."],
  [/^(CarPlay|Android Auto) was not installed on the CIC when the CIC menu last ran\.$/, "CIC menüsü son açıldığında CIC'de $1 kurulu değildi."],
  [/^(CarPlay|Android Auto) was installed on the CIC when the CIC menu last ran\.$/, "CIC menüsü son açıldığında CIC'de $1 kuruluydu."],
  [/^The reports on this stick do not show whether (CarPlay|Android Auto) is installed now\..*$/s, "Bellekteki kayıtlardan şu anda $1 kurulu mu anlaşılmıyor. CIC'den kontrol edin."],
  [/^Unsupported CIC software version for this CarPlay release\..*$/s, "CIC yazılımınız bu CarPlay sürümüyle uyumlu değil. Hiçbir şey bozulmadı."],
  [/^Unsupported CIC software version: the CIC menu offered no CarPlay.*$/s, "CIC yazılımınız desteklenmiyor, bu yüzden menüde CarPlay kurulumu çıkmadı. Hiçbir şey değişmedi."],
  [/^Insufficient free space on the CIC for CPPlugin\.$/s, "CIC'de CarPlay için yeterli boş alan yok."],
  [/^CarPlay installation stopped partway through\..*$/s, "CarPlay kurulumu yarıda kaldı. Belleği yeniden hazırlayıp tekrar deneyin veya başka bir bellek kullanın (USB 2.0, en fazla 32 GB)."],
  [/^CarPlay installed without MFi identity files.*$/s, "CarPlay kuruldu, ama kimlik dosyaları yok. certificate.p7b ve identity.pk8 kurulana kadar iPhone bağlanmaz."],
  [/^CarPlay is installed\. Connect iPhone.*$/s, "CarPlay kurulu. iPhone'u torpido gözündeki USB girişine takın ve CD/Multimedya > CarPlay > Bağlan'ı açın (REMOTE_HMI = aktiv kodlaması gerekir)."],
  [/^CarPlay installer did not finish.*$/s, "CarPlay kurulumu tamamlanmadı. Kontak kapanmış veya bellek erken çıkarılmış olabilir."],
  [/^Installed, but REMOTE_HMI = aktiv.*$/s, "Kuruldu, ama CIC'de REMOTE_HMI = aktiv kodlaması eksik görünüyor."],
  [/^CIC install menu ran, but.*$/s, "CIC'de kurulum menüsü açıldı, ama CarPlay kurulmadı. Belleği torpido gözündeki USB girişine takıp Install CarPlay'i seçin."],
  [/^Android Auto was not fully removed\..*$/s, "Android Auto tam kaldırılamadı. Kaldırma belleğini bir kez daha takın."],
  [/^Android Auto was not installed on this CIC.*$/s, "Bu CIC'de Android Auto kurulu değildi, kaldırılacak bir şey yok."],
  [/^Android Auto removed\. The CIC restarted\.$/s, "Android Auto kaldırıldı. CIC yeniden başladı."],
  [/^Android Auto removed\. Restart the CIC by hand.*$/s, "Android Auto kaldırıldı. CIC'yi elle yeniden başlatın: ses düğmesini yaklaşık 30 saniye basılı tutun."],
  [/^Unsupported CIC software \(not C1A.*$/s, "CIC yazılımınız desteklenmiyor (C1A veya C16A değil). Android Auto kurulmadı, hiçbir şey değişmedi."],
  [/^Unsupported CIC DSP image for this AAPlugin release\. The installer rolled back all changes\.$/, "CIC yazılımınız bu Android Auto sürümüyle uyumlu değil. Kurulum yaptığı tüm değişiklikleri geri aldı."],
  [/^Unsupported CIC DSP image for this AAPlugin release\. The installer could not undo its changes\..*$/s, "CIC yazılımınız bu Android Auto sürümüyle uyumlu değil. Kurulum yaptığı değişiklikleri geri alamadı. Tekrar denemesi için belleği bir kez daha takın."],
  [/^Unsupported CIC DSP image for this AAPlugin release\..*$/s, "CIC yazılımınız bu Android Auto sürümüyle uyumlu değil."],
  [/^Android Auto installation failed\. The installer rolled back all changes\..*$/s, "Android Auto kurulamadı. Kurulum yaptığı tüm değişiklikleri geri aldı. Belleği yeniden hazırlayıp tekrar deneyin."],
  [/^Android Auto installation failed\. The installer could not undo its changes\..*$/s, "Android Auto kurulamadı. Kurulum yaptığı değişiklikleri geri alamadı. Tekrar denemesi için belleği bir kez daha takın."],
  [/^Android Auto installation failed\..*$/s, "Android Auto kurulamadı. Belleği yeniden hazırlayıp tekrar deneyin."],
  [/^Android Auto installed, but REMOTE_HMI.*$/s, "Android Auto kuruldu, ama CIC / HU_CIC'de REMOTE_HMI = aktiv kodlaması eksik."],
  [/^Android Auto is installed, but the CIC did not restart\..*$/s, "Android Auto kuruldu, ama CIC yeniden başlamadı. CIC'yi elle yeniden başlatın: ses düğmesini yaklaşık 30 saniye basılı tutun."],
  [/^Android Auto is installed\. Connect your phone.*$/s, "Android Auto kurulu. Telefonu veri kablosuyla bağlayın ve Multimedya > Android Auto'yu açın."],
  [/^The Android Auto installer did not finish\..*$/s, "Android Auto kurulumu tamamlanmadı. Belleği bir kez daha takın veya aşağıdaki kayıtlara bakın."],
  [/^Found (\d+) log\/text file\(s\).*$/s, "USB bellekte $1 günlük dosyası bulundu. İçerikleri aşağıda."],
  [/^No CIC install logs found.*$/s, "Bu bellekte henüz CIC kurulum kaydı yok. CIC tamamen açıldıktan sonra belleği araca takın ve kendiliğinden yeniden başlamasını bekleyin."],
  [/^Note: CICVER dump folder detected.*$/s, "Not: Bellekte CICVER klasörü var. fs0.img dosyasını kimseyle paylaşmayın, aracınıza özel bilgiler içerir."],
  [/^Note: AADUMP folder detected.*$/s, "Not: Bellekte AADUMP klasörü var (desteklenmeyen CIC yazılımının dökümü)."],
];

export function backendText(message: string): string {
  if (getLang() !== "tr") return message;
  for (const [pattern, turkish] of TURKISH) {
    if (pattern.test(message)) return message.replace(pattern, turkish);
  }
  return message;
}
