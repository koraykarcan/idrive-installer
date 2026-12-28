import { getLang } from "./i18n";

/**
 * The Rust side reports in English, which is also what goes to the log file and bug reports.
 * This gives Turkish users the messages they are most likely to meet in their own language;
 * anything not listed is shown as it came.
 */
export const TURKISH: ReadonlyArray<[RegExp, string]> = [
  [/^Cannot connect to (\S+) \((.*)\)\. Check ENET.*$/s, "$1 adresine bağlanılamadı. ENET kablosunu, IP adresini ve kontağı kontrol edin. ($2)"],
  [/^SSH authentication failed\..*$/s, "SSH girişi başarısız. root parolasını kontrol edin (kilidi açılmış NBT EVO'da boş bırakın)."],
  [/^SSH handshake timed out$/, "Ünite SSH bağlantısına zamanında yanıt vermedi."],
  [/^SSH handshake failed \((.*?)\): (.*)$/s, "SSH bağlantısı kurulamadı ($1): $2"],
  [/^SSH command timed out after (\d+)s$/, "Ünite komuta $1 saniye içinde yanıt vermedi."],
  [/^HOST_KEY_MISMATCH: expected (\S+), head unit presented (\S+)\. .* The work that was started may still go on\..*$/s, "Bu adreste artık başka bir SSH anahtarı var. Beklenen: $1, gelen: $2. Parola gönderilmedi. Başlatılan işlem ünitede hâlâ sürüyor olabilir. Kontağı 5 dakika açık tutun, sonra aynı üniteye yeniden bağlanıp kontrol edin."],
  [/^HOST_KEY_MISMATCH: expected (\S+), head unit presented (\S+)\. .*$/s, "Ünitenin SSH anahtarı değişmiş. Beklenen: $1, gelen: $2. Parola gönderilmeden durduruldu."],
  [/^(?:Refused: connected unit is|Unit mismatch: expected).*$/s, "Bağlı ünite bu paketle uyuşmuyor. Ünitede hiçbir şey değiştirilmedi."],
  [/^Not enough free space on (\S+): (\d+) MB available, (\d+) MB required\..*$/s, "Ünitede yeterli boş alan yok ($1): $2 MB boş, $3 MB gerekli. Hiçbir şey yazılmadı."],
  [/^Low free space on head unit: (\d+) MB available\.$/, "Ünitede boş alan az: $1 MB."],
  [/^An installation is still running on the head unit\..*$/s, "Ünitede hâlâ süren bir kurulum var. Birkaç dakika bekleyip tekrar deneyin."],
  [/^Nothing was changed on the head unit\. (.*)$/s, "Ünitede hiçbir şey değiştirilmedi. ($1)"],
  [/^The head unit did not say what is installed\..*$/s, "Ünite nelerin kurulu olduğunu bildirmedi. Hiçbir şey değiştirilmedi. Kabloyu kontrol edip tekrar deneyin."],
  [/^Failed to prepare staging directory (\S+): (.*)$/s, "Ünitede geçici klasör hazırlanamadı ($1): $2"],
  [/^The installation could not be started: (.*) Nothing was changed on the head unit\.$/s, "İşlem başlatılamadı: $1 Ünitede hiçbir şey değiştirilmedi."],
  [/^Head unit compatibility check did not finish \(exit (\S+)\)\..*$/s, "Ünitedeki uyumluluk testi tamamlanmadı (çıkış kodu $1). Hiçbir şey kurulmadı. Üniteyi yeniden başlatıp tekrar deneyin."],
  [/^The operation failed\. Android Auto is not complete on the head unit\..*?\((.*)\)$/s, "İşlem başarısız oldu, Android Auto ünitede yarım kaldı. Üniteyi yeniden başlatıp tekrar deneyin. ($1)"],
  [/^The operation failed\. Nothing was changed on the head unit\. \((.*)\)$/s, "İşlem başarısız oldu. Ünitede hiçbir şey değişmedi. ($1)"],
  [/^The operation failed\. The previous version is installed again\. Restart the head unit before you drive\. \((.*)\)$/s, "İşlem başarısız oldu, önceki sürüm geri yüklendi. Yola çıkmadan önce üniteyi yeniden başlatın. ($1)"],
  [/^The operation failed\. The previous version is installed again\. \((.*)\)$/s, "İşlem başarısız oldu, önceki sürüm geri yüklendi. ($1)"],
  [/^The operation failed\. The incomplete installation was removed; CarPlay is not installed\. Restart the head unit before you drive\. \((.*)\)$/s, "İşlem başarısız oldu, yarım kalan kurulum temizlendi. CarPlay kurulu değil. Yola çıkmadan önce üniteyi yeniden başlatın. ($1)"],
  [/^The operation failed\. The incomplete installation was removed; CarPlay is not installed\. \((.*)\)$/s, "İşlem başarısız oldu, yarım kalan kurulum temizlendi. CarPlay kurulu değil. ($1)"],
  [/^The operation failed and the previous state could not be restored.*?\((.*)\)$/s, "İşlem başarısız oldu ve önceki durum tam geri yüklenemedi. Üniteyi yeniden başlatmayın, tekrar deneyin. ($1)"],
  [/^The job ended without a result\..*?\((.*)\)$/s, "İşlem sonuç bildirmeden bitti. Devam etmeden önce üniteyi yeniden kontrol edin. ($1)"],
  [/^The connection to the head unit is lost, but.*?\((.*)\)$/s, "Üniteyle bağlantı koptu, ama kurulum ünitede devam ediyor. Kontağı 5 dakika açık tutun, sonra yeniden bağlanıp kontrol edin. ($1)"],
  [/^The head unit restarted during the installation\..*$/s, "Ünite işlem sırasında yeniden başladı. Devam etmeden önce üniteyi yeniden kontrol edin."],
  [/^The connection was lost while the installation was starting\..*$/s, "İşlem başlarken bağlantı koptu. Ünitede bir şeyin değişip değişmediği bilinmiyor. Devam etmeden önce üniteyi yeniden kontrol edin."],
  [/^Dry run failed \(exit (\d+)\): (.*)\. Nothing was changed\.$/s, "Deneme çalıştırması başarısız oldu ($1): $2. Hiçbir şey değiştirilmedi."],
  [/^Offline mode: package is not cached locally\.$/, "İnternet yok ve bu paket daha önce indirilmemiş."],
  [/^No HSFZ gateway found\..*$/s, "Araç ağ geçidi bulunamadı. Üniteyi elle yeniden başlatmak için güç düğmesini yaklaşık 30 saniye basılı tutun."],
  [/^No BMW HSFZ gateway found on ENET\..*$/s, "ENET üzerinde araç bulunamadı. Kabloyu takıp kontağı açın veya ağ geçidi IP adresini elle girin. Hiçbir şey indirilmedi."],
  [/^BRICK PREVENTION REFUSAL: (.*)$/s, "Üniteyi bozmamak için durduruldu: $1"],
  [/^This release does not protect this head unit against a restart loop\. Choose (\S+) or newer\..*$/s, "Bu sürüm, üniteniz sürekli yeniden başlarsa onu koruyamaz. $1 veya daha yenisini seçin. Hiçbir şey kurulmadı."],
  [/^The chosen release is older than the installed one.*$/s, "Seçilen sürüm kurulu olandan eski ve geride dosya bırakır. Kurulu sürümü veya daha yenisini seçin. Hiçbir şey değiştirilmedi."],
  [/^Could not read from the head unit which CarPlay Advanced Settings is installed \(exit (-?\d+)\)\..*$/s, "Hangi CarPlay Advanced Settings sürümünün kurulu olduğu üniteden okunamadı (çıkış kodu $1). Tekrar deneyin. Hiçbir şey değiştirilmedi."],
  [/^The head unit has a record of CarPlay Advanced Settings, but its version cannot be read\..*$/s, "Ünitede CarPlay Advanced Settings kaydı var, ancak sürümü okunamıyor. Hangi sürümün onu tamamen kaldırabileceği belli değil. Hiçbir şey değiştirilmedi."],
  [/^This is an NBT EVO without iDrive 5 or 6 software.*$/s, "Bu, iDrive 5 veya 6 yazılımı olmayan bir NBT EVO (büyük olasılıkla iDrive 4, yazılım 001.xxx). NBT EVO paketleri iDrive 5 veya 6 ister. Ünite yeni açıldıysa 2 dakika bekleyip yeniden kontrol edin. Hiçbir şey yazılmadı."],
  [/^Could not tell yet whether this is an NBT or an NBT EVO \(node (\S*):.*$/s, "Ünitenin NBT mi NBT EVO mu olduğu henüz anlaşılamadı ($1: hu-intel ve hu-omap kartı görülmedi). iDrive tamamen açılana kadar bekleyin (kontak açıldıktan sonra yaklaşık 2 dakika) ve yeniden deneyin. Hiçbir şey yazılmadı."],
  [/^This is an NBT, but the board that answers over SSH has no HMI data folder \((\S+)\)\..*$/s, "Bu bir NBT, ancak SSH üzerinden yanıt veren kartta HMI veri klasörü ($1) yok. iDrive hâlâ açılıyorsa 2 dakika bekleyip tekrar deneyin. Hiçbir şey değiştirilmedi."],
  [/^Could not read the head unit's CarPlay library \((.*)\)\. Nothing was written\.$/s, "Ünitenin CarPlay kütüphanesi okunamadı ($1). Hiçbir şey yazılmadı."],
  [/^Python 3 is required.*$/s, "Bu araç için Python 3 gerekli, ancak bilgisayarda bulunamadı."],
  [/^The head unit is restarting\.$/, "Ünite yeniden başlıyor."],
  [/^The head unit accepted the restart\. .*$/s, "Ünite yeniden başlatmayı kabul etti. Ekran yaklaşık 3 dakika siyah kalabilir."],
  [/^SSH connection closed before the head unit reported .*$/s, "Bağlantı, ünite sonucu bildirmeden kesildi. Kabloyu kontrol edin, 2 dakika bekleyip üniteyi yeniden kontrol edin."],
  [/^The head unit refused to run a command over SSH.*$/s, "Ünite SSH üzerinden komut çalıştırmayı reddetti."],
  [/^The head unit gave no complete answer \(exit (-?\d+)\)\..*$/s, "Ünite eksik yanıt verdi (çıkış kodu $1). Açılıyor veya kapanıyor olabilir: 2 dakika bekleyip tekrar deneyin. Ünitede hiçbir şey değiştirilmedi."],
  [/^Remote mkdir\/cat failed \(exit (-?\d+)\) for (.+?): (.*)$/s, "Dosya üniteye yazılamadı: $2 (çıkış kodu $1). $3"],
  [/^(?:Failed to open SSH channel|SSH exec error|Upload stream error): (.*)$/s, "SSH bağlantısı üzerinden komut çalıştırılamadı: $1"],
  [/^The link dropped while the head unit was (?:installing|removing).*$/s, "Ünite işlemi yaparken bağlantı kesildi. İşlem kendi kendine biter: 2 dakika bekleyip üniteyi yeniden kontrol edin."],
  [/^Not restarted: this is not the selected head unit \(expected (\S+), detected (\S+)\)\..*$/s, "Yeniden başlatılmadı: bağlı ünite seçilen ünite değil (seçilen: $1, bulunan: $2). iDrive hâlâ açılıyorsa 2 dakika bekleyip tekrar deneyin."],
  [/^Not restarted: the head unit is still installing or removing a package\..*$/s, "Yeniden başlatılmadı: ünitede hâlâ süren bir kurulum veya kaldırma var. Birkaç dakika bekleyip tekrar deneyin."],
  [/^Not restarted: the head unit did not say whether .*\(SSH authentication failed\..*\)$/s, "Yeniden başlatılmadı: SSH girişi başarısız olduğu için ünitede süren bir işlem olup olmadığı sorulamadı. root parolasını kontrol edip tekrar deneyin."],
  [/^Not restarted: the head unit did not say whether .*? about 30 seconds\. \((.*)\)$/s, "Yeniden başlatılmadı: ünite, süren bir kurulum veya kaldırma olup olmadığını bildirmedi. Birkaç dakika bekleyip tekrar deneyin. Durum değişmezse ünitenin güç düğmesini yaklaşık 30 saniye basılı tutun. ($1)"],
  [/^Not restarted: what this app started on the head unit may still be running\..*$/s, "Yeniden başlatılmadı: bu uygulamanın ünitede başlattığı işlem hâlâ sürüyor olabilir. Kontağı 5 dakika açık tutun, sonra yeniden bağlanıp kontrol edin."],
  [/^CIC HIGH has no SSH\.$/, "CIC HIGH ünitesinde SSH yok."],
  [/^Expected QNX on NBT EVO, but detected '(.*?)' \((.*?)\)\..*$/s, "Bağlı ünite NBT EVO değil (bulunan sistem: $1, $2). Ünitede hiçbir şey değiştirilmedi."],
  [/^Unexpected NBT EVO board '(.*?)'.*$/s, "Beklenmeyen NBT EVO kartı: $1. Ünitede hiçbir şey değiştirilmedi."],
  [/^Could not locate iDrive 5\/6 HMI folder on QNX node '(.*?)'.*$/s, "Ünitede iDrive 5/6 klasörü bulunamadı ($1). Ünitede hiçbir şey değiştirilmedi."],
  [/^Head unit accepted HSFZ hard reset via (\S+)\.$/, "Ünite yeniden başlatmayı kabul etti ($1)."],
  [/^(.+?) is already installed with identical files\.$/, "$1 zaten aynı dosyalarla kurulu."],
  [/^(.+?) installed (into slot \S+ )?and verified\. Reboot.*$/, "$1 kuruldu ve doğrulandı. Üniteyi yeniden başlatın."],
  [/^(.+?) (?:uninstalled|removed)\. Reboot the head unit now\.$/, "$1 kaldırıldı. Üniteyi şimdi yeniden başlatın."],
  [/^(?:(.+?) is not installed; |Not installed: )nothing to remove\.$/, "Kurulu değil, kaldırılacak bir şey yok."],
  [/^USB update (\S+) written and SHA-256 verified on (.+)\. Eject safely.*$/s, "$1 dosyası $2 belleğine yazıldı ve doğrulandı. Belleği güvenli çıkarın, araçta iDrive > Ayarlar > Yazılım güncelleme'yi çalıştırın. iDrive \"işlem şu anda yapılamıyor\" gibi bir hata gösterir, bu beklenen bir durumdur. Sonra belleği çıkarın, arabayı kilitleyip 10 ile 30 dakika bekleyin ve kontağı yeniden açın."],
  [/^USB drive (.+) is not empty \(found: (.*)\)\..*$/s, "USB bellek $1 boş değil (bulunan: $2). Dosya bellekte tek başına olmalı. Hiçbir şey yazılmadı veya silinmedi."],
  [/^Refused path .*: not a currently mounted removable USB drive\.$/, "Seçilen konum takılı bir USB bellek değil. Listeyi yenileyip tekrar seçin."],
  [/^Cannot reach GitHub: (.*)$/s, "GitHub'a ulaşılamadı: $1"],
  [/^GitHub API rate limit exceeded .*$/s, "GitHub istek sınırına ulaşıldı. Birkaç dakika bekleyin veya önceden indirdiğiniz paketi kullanın."],
];

export function backendText(message: string): string {
  if (getLang() !== "tr") return message;
  for (const [pattern, turkish] of TURKISH) {
    if (pattern.test(message)) return message.replace(pattern, turkish);
  }
  return message;
}
