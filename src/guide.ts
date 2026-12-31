import type { UnitFamily } from "./api";

/**
 * Text of the How to Install page, as [Turkish, English].
 *
 * `{key}` stands for the label with that key in `i18n.ts`, so the guide always names buttons as they
 * appear on screen. Facts come from the packages' own documentation; keep them in step with it.
 */
export type GuideText = readonly [tr: string, en: string];

export interface GuideSteps {
  title: GuideText;
  steps: readonly GuideText[];
}

export interface UnitGuide {
  /** Read this first: something that can cost the user money or the installation. */
  warning?: GuideText;
  need: readonly GuideText[];
  parts: readonly GuideSteps[];
  problems: ReadonlyArray<{ problem: GuideText; answer: GuideText }>;
  links: ReadonlyArray<{ label: string; url: string }>;
}

const HOME: GuideText = ["Evde (internet varken)", "At home (with internet)"];
const CAR: GuideText = ["Arabada", "In the car"];

const PARK: GuideText = [
  "Arabayı P konumuna alın, kontağı açın. Akü dolu olsun, varsa şarj cihazı bağlayın. İş bitene kadar kontağı kapatmayın.",
  "Put the car in P and switch the ignition on. The battery must be well charged; connect a charger if you have one. Leave the ignition on until you are done.",
];
const PLUG_ENET: GuideText = [
  "ENET kablosunun bir ucunu direksiyonun altındaki OBD soketine, diğerini bilgisayara takın. VPN açıksa kapatın.",
  "Plug the ENET cable into the OBD socket under the steering wheel and into your computer. Turn off any VPN.",
];
const PRE_DOWNLOAD: GuideText = [
  "Bir sürümün yanındaki \"{preDownloadBtn}\" düğmesine basın. \"{badgeCached}\" yazısı çıkınca hazırdır.",
  "Press \"{preDownloadBtn}\" next to a release. It is ready when \"{badgeCached}\" appears.",
];
const CHECK: GuideText = [
  "\"{probeBtn}\" düğmesine basın. Bu adım yalnızca okur. \"{badgeMatch}\" yazarsa devam edin.",
  "Press \"{probeBtn}\". This only reads. Continue if it says \"{badgeMatch}\".",
];
const INSTALL: GuideText = [
  "Onay kutusunu işaretleyip \"{installBtn}\" düğmesine basın. Başarı mesajını görene kadar kabloya ve kontağa dokunmayın.",
  "Tick the confirmation box and press \"{installBtn}\". Leave the cable and the ignition alone until you see the success message.",
];
const NEED_ENET: GuideText = [
  "ENET kablosu. Bilgisayarınızda ağ girişi yoksa USB ağ adaptörü de gerekir.",
  "An ENET cable. If your computer has no network port, also a USB network adapter.",
];
const NEED_DATA_CABLE: GuideText = [
  "Telefon için veri taşıyan, kısa ve sağlam bir USB kablosu. Yalnızca şarj eden kablo çalışmaz.",
  "A short, good USB cable that carries data for the phone. A charge-only cable does not work.",
];
const PROBLEM_NOT_FOUND: GuideText = ["Ünite bulunamıyor", "The head unit is not found"];
const PROBLEM_CONNECTION_LOST = {
  problem: ["Kurulum sırasında bağlantı koptu", "The connection dropped during the installation"],
  answer: [
    "Kurulum yarım kalmış olabilir, üniteyi yeniden başlatmayın. Kabloyu düzeltip 5 dakika bekleyin, \"{probeBtn}\" düğmesine basın ve paketi yeniden kurun. Hata sürerse üniteyi yeniden başlatmadan projenin sayfasında sorun.",
    "The installation may be half done, so do not restart the head unit. Fix the cable, wait 5 minutes, press \"{probeBtn}\" and install again. If it still fails, ask on the project's page before you restart.",
  ],
} as const;
/** On NBT the app goes on by itself while a staged package is sent, and nothing uses its files before the end. */
const PROBLEM_CONNECTION_LOST_NBT = {
  problem: PROBLEM_CONNECTION_LOST.problem,
  answer: [
    "Kontağı kapatmayın ve kabloyu yeniden takın. valinet paketinin dosyaları gönderilirken koptuysa program üniteyi 3 dakikaya kadar bekler ve kaldığı yerden kendisi sürdürür. Program hata gösterirse üniteyi yeniden başlatmayın: 5 dakika bekleyin, \"{probeBtn}\" düğmesine basın ve paketi yeniden kurun. Hata sürerse üniteyi yeniden başlatmadan projenin sayfasında sorun.",
    "Leave the ignition on and plug the cable back in. If it dropped while the files of a valinet package were being sent, the app waits up to 3 minutes for the head unit and goes on by itself. If the app shows an error, do not restart the head unit: wait 5 minutes, press \"{probeBtn}\" and install again. If it still fails, ask on the project's page before you restart.",
  ],
} as const;
/** On EntryNav2 the job runs on the head unit by itself, for CarPlay and for Android Auto. */
const PROBLEM_CONNECTION_LOST_ENTRYNAV2 = {
  problem: PROBLEM_CONNECTION_LOST.problem,
  answer: [
    "Ünite kurulumu kendi başına sürdürür. Kontağı kapatmayın, üniteyi yeniden başlatmayın, kabloyu yeniden takın: program kendisi yeniden bağlanır. Program vazgeçerse kontağı 5 dakika daha açık tutun, sonra yeniden bağlanıp \"{probeBtn}\" düğmesine basın ve paketi yeniden kurun. Bağlantı dosyalar daha gönderilirken koptuysa da yeniden kurmak doğrudur.",
    "The head unit goes on with the installation by itself. Leave the ignition on, do not restart the head unit, and plug the cable back in: the app reconnects by itself. If the app gives up, keep the ignition on for 5 more minutes, then connect again, press \"{probeBtn}\" and install again. Installing again is also right if the connection dropped while files were still being sent.",
  ],
} as const;

export const GUIDES: Record<UnitFamily, UnitGuide> = {
  entrynav2: {
    need: [
      NEED_ENET,
      [
        "Ünitede açık SSH ve root parolası. Bu uygulama EntryNav2'de SSH açamaz ve parolayı veremez.",
        "Open SSH on the head unit and its root password. This app cannot open SSH on EntryNav2 and cannot supply the password.",
      ],
      [
        "SSH kapalıysa önce BMW kodlaması yapan birine açtırın. NBT ve NBT EVO için olan SSH araçları EntryNav2'de çalışmaz, denemeyin.",
        "If SSH is closed, have someone who codes BMWs open it first. The SSH tools for NBT and NBT EVO do not work on EntryNav2, so do not try them.",
      ],
      NEED_DATA_CABLE,
    ],
    parts: [
      {
        title: HOME,
        steps: [
          [
            "EntryNav2 sayfasını açıp Apple CarPlay veya Android Auto'yu seçin.",
            "Open the EntryNav2 page and choose Apple CarPlay or Android Auto.",
          ],
          [
            "Günlük kullanım için yanında \"{badgePrerelease}\" veya \"{channelBeta}\" yazmayan bir sürüm seçin. CarPlay test sürümünde park sensörleri ekrana kendiliğinden gelmeyebilir, onlara güvenmeyin.",
            "For daily use, choose a release that is not marked \"{badgePrerelease}\" or \"{channelBeta}\". With the CarPlay test version, the parking sensors may not come up by themselves, so do not rely on them.",
          ],
          PRE_DOWNLOAD,
        ],
      },
      {
        title: CAR,
        steps: [
          PARK,
          PLUG_ENET,
          [
            "\"{discoverBtn}\" düğmesine, sonra bulunan ünitenin yanındaki \"{useCandidate}\" düğmesine basın. Bulunamazsa adrese 169.254.1.0 yazın. Sonra root parolasını girin.",
            "Press \"{discoverBtn}\", then \"{useCandidate}\" next to the unit it finds. If nothing is found, type 169.254.1.0 as the address. Then enter the root password.",
          ],
          CHECK,
          INSTALL,
          [
            "\"{rebootBtn}\" düğmesine basın. Ekran yaklaşık 3 dakika siyah kalabilir, bu normaldir.",
            "Press \"{rebootBtn}\". The screen can stay black for about 3 minutes. This is normal.",
          ],
        ],
      },
      {
        title: ["Apple CarPlay'i ilk kez açma", "Opening Apple CarPlay for the first time"],
        steps: [
          [
            "Ses için iPhone'u arabanın Bluetooth'uyla eşleştirin.",
            "For sound, pair the iPhone with the car's Bluetooth.",
          ],
          [
            "iDrive'da Medya > Apple CarPlay'i açın. \"USB cable instead of wireless\" seçeneğini açıp iPhone'u kabloyla takın.",
            "In iDrive open Media > Apple CarPlay. Turn on \"USB cable instead of wireless\" and plug in the iPhone.",
          ],
          ["\"Start Apple CarPlay\"i seçin.", "Select \"Start Apple CarPlay\"."],
        ],
      },
      {
        title: ["Android Auto'yu ilk kez açma", "Opening Android Auto for the first time"],
        steps: [
          [
            "iDrive'da Medya > Android Auto > \"Start Android Auto\"yu seçin.",
            "In iDrive select Media > Android Auto > \"Start Android Auto\".",
          ],
          [
            "Telefonu arabanın Bluetooth'uyla eşleştirin ve telefonda çıkan izni onaylayın.",
            "Pair the phone with the car's Bluetooth and accept the car on the phone.",
          ],
          [
            "Telefon daha önce eşleştirilmişse arabadan silin, Android Auto açıkken yeniden eşleştirin.",
            "If the phone was paired before, remove it from the car and pair it again while Android Auto is running.",
          ],
          [
            "Ünitenizde Wi-Fi yoksa başlatmadan önce \"USB cable instead of wireless\" seçeneğini açıp telefonu kabloyla takın.",
            "If your head unit has no Wi-Fi, turn on \"USB cable instead of wireless\" before you start and plug in the phone.",
          ],
        ],
      },
      {
        title: ["Güncelleme ve kaldırma", "Updating and removing"],
        steps: [
          [
            "Android Auto'yu güncellemeden veya kaldırmadan önce iDrive'da Medya > Android Auto > \"Stop Android Auto\"yu seçin.",
            "Before you update or remove Android Auto, stop it in iDrive: Media > Android Auto > \"Stop Android Auto\".",
          ],
          [
            "CarPlay 0.4.2-beta.6 veya daha yeniyse arabadaki CarPlay menüsünden USB bellekle güncelleyin. Ayarlarınız silinmez.",
            "If you have CarPlay 0.4.2-beta.6 or newer, update with a USB stick from the CarPlay menu in the car. Your settings are kept.",
          ],
          [
            "Bu uygulamayla güncellemek için yeni sürümü seçip kurun. CarPlay ayarlarınız ve telefon eşleştirmeleriniz silinmez.",
            "To update with this app, choose the new release and install it. Your CarPlay settings and phone pairings are kept.",
          ],
          [
            "Kaldırmak için kurulumdaki gibi bağlanıp CarPlay veya Android Auto'yu seçin. \"{probeBtn}\" düğmesine basın, onay kutusunu işaretleyin, \"{uninstallBtn}\", sonra \"{rebootBtn}\" düğmesine basın.",
            "To remove, connect as for the installation and choose CarPlay or Android Auto. Press \"{probeBtn}\", tick the confirmation box, press \"{uninstallBtn}\", then \"{rebootBtn}\".",
          ],
          [
            "İki paket de kuruluysa bu adımı her biri için ayrı ayrı yapın. CarPlay'i kaldırmak telefon eşleştirmelerini siler.",
            "If both packages are installed, do this once for each. Removing CarPlay erases its phone pairings.",
          ],
        ],
      },
    ],
    problems: [
      {
        problem: PROBLEM_NOT_FOUND,
        answer: [
          "Kabloyu ve kontağı kontrol edin, adrese 169.254.1.0 yazıp yeniden deneyin.",
          "Check the cable and the ignition, type 169.254.1.0 as the address and try again.",
        ],
      },
      PROBLEM_CONNECTION_LOST_ENTRYNAV2,
      {
        problem: ["Medya menüsünde görünmüyor", "It does not appear in the Media menu"],
        answer: [
          "Önce üniteyi yeniden başlatın. Yine yoksa araçta BMW uygulamaları kodlamayla kapalı olabilir (A4A, A4A_REMOTE_APPS, REMOTE_HMI). Kodlama bilen birine sorun.",
          "Restart the head unit first. If it is still missing, BMW apps may be switched off in the car's coding (A4A, A4A_REMOTE_APPS, REMOTE_HMI). Ask someone who codes BMWs.",
        ],
      },
    ],
    links: [
      { label: "Apple CarPlay", url: "https://github.com/oguzkarcan/EntryNav2-CarPlay#quick-start" },
      {
        label: "Uyumluluk / Compatibility",
        url: "https://github.com/oguzkarcan/EntryNav2-CarPlay/blob/main/docs/COMPATIBILITY.md",
      },
      {
        label: "Android Auto",
        url: "https://github.com/Jiraiya43/EntryNav2-Android-Auto/blob/main/docs/INSTALLATION.md",
      },
    ],
  },

  nbt: {
    need: [
      [
        "Araçta REMOTE_HMI kodlaması açık olmalı. Kapalıysa kurulan paket ekranda görünmez. Bunu kodlama bilen biri E-Sys ile açabilir. Önce eski kodlamayı yedekletin.",
        "REMOTE_HMI must be active in the car's coding. Without it the installed package does not show up. Someone who codes BMWs can turn it on with E-Sys. Have the old coding saved first.",
      ],
      [
        "TERMINAL_UI her ünitede yoktur ve araç sahiplerine göre CarPlay onsuz da çalışıyor. valinet onu olduğu gibi bırakmayı öneriyor, JayJay3071 belgeleri ise varsa açık olmasını istiyor. Kodlama programı kabul etmiyorsa asla zorlamayın: bazı araçlarda ekran karardı ve eski kodlamayı geri yüklemek gerekti.",
        "Not every unit has TERMINAL_UI, and owners report that CarPlay works without it. valinet advises leaving it as it is; JayJay3071's documentation wants it active if the unit has it. If the coding tool refuses it, never force it: in some cars the screen went black and the old coding had to be restored.",
      ],
      [
        "USB yolu için: içi boş, FAT32 bir USB bellek. SSH gerekmez, ama bu yol yeni ve az araçta denendi.",
        "For the USB way: an empty FAT32 USB stick. No SSH needed, but this way is new and tried in few cars.",
      ],
      [
        "Kablo yolu için: ENET kablosu, açık SSH ve ünitenin root parolası. Fabrika çıkışı NBT'de SSH kapalıdır.",
        "For the cable way: an ENET cable, open SSH and the head unit's root password. SSH is closed on a stock NBT.",
      ],
      NEED_DATA_CABLE,
    ],
    parts: [
      {
        title: ["1. yol: USB bellek (SSH gerekmez)", "Way 1: USB stick (no SSH needed)"],
        steps: [
          [
            "Evde NBT sayfasını açıp valinet/nbt-aacp kartını, sonra \"{transportUsb}\" seçeneğini seçin.",
            "At home, open the NBT page and choose the valinet/nbt-aacp card, then \"{transportUsb}\".",
          ],
          [
            "Bir sürüm ve USB belleğinizi seçin, onay kutusunu işaretleyip \"{prepareNbtUsbBtn}\" düğmesine basın. Bitince \"{usbEjectBtn}\"ı seçin.",
            "Choose a release and your USB stick, tick the confirmation box and press \"{prepareNbtUsbBtn}\". When it is done, select \"{usbEjectBtn}\".",
          ],
          PARK,
          [
            "Belleği araca takın, MENU > Ayarlar > Yazılım güncelleme'yi açın. iDrive \"işlem şu anda yapılamıyor\" gibi bir hata gösterir. Bu beklenen bir durumdur, dosyalar o sırada kopyalanmıştır.",
            "Plug the stick into the car and open MENU > Settings > Software update. iDrive shows an error such as \"Operation currently not available\". That is expected; the files are already copied by then.",
          ],
          [
            "Belleği çıkarın, arabayı kilitleyip anahtarı uzaklaştırın. 10 ile 30 dakika bekleyip kontağı yeniden açın.",
            "Take the stick out, lock the car and keep the key away. Wait 10 to 30 minutes, then switch the ignition on again.",
          ],
        ],
      },
      {
        title: ["2. yol: ENET kablosu", "Way 2: ENET cable"],
        steps: [
          [
            "SSH kapalıysa önce onu açtırın. HU Tool ile hazırlanmış NBT_SSH.BIN dosyanız varsa \"{navSshOpen}\" sayfası onu USB belleğe yazar. Dikkat: bu dosya ünitenin güvenlik duvarını kapalı, SSH'yi açık tutar. 1. yol (USB bellek) için SSH gerekmez. SSH açılınca aynı sayfadaki \"{permanentBtn}\" düğmesi, SSH'nin araba uyuduktan sonra 22 numaralı porttan yanıt vermesini sağlayan ayarı kaydeder.",
            "If SSH is closed, get it opened first. If you have an NBT_SSH.BIN file made with HU Tool, the \"{navSshOpen}\" page writes it to a USB stick. Be aware: this file keeps the head unit's firewall off and SSH open. Way 1 (USB stick) needs no SSH. When SSH is open, \"{permanentBtn}\" on the same page stores the setting with which SSH answers on port 22 after the car has slept.",
          ],
          [
            "Evde NBT sayfasında bir paket seçin. Bir sürümün yanındaki \"{preDownloadBtn}\" düğmesine basın.",
            "At home, choose a package on the NBT page. Press \"{preDownloadBtn}\" next to a release.",
          ],
          [
            "Arabada JayJay3071 paketinin 2026.11.28 veya daha eski sürümü varsa önce kaldırıp üniteyi yeniden başlatın.",
            "If the car has version 2026.11.28 or older of the JayJay3071 package, remove it and restart the head unit first.",
          ],
          PARK,
          PLUG_ENET,
          [
            "\"{discoverBtn}\" düğmesine, sonra bulunan ünitenin yanındaki \"{useCandidate}\" düğmesine basın ve root parolasını girin. SSH'yi HU Tool dosyasıyla açtıysanız portu 31 yapın.",
            "Press \"{discoverBtn}\", then \"{useCandidate}\" next to the unit it finds, and enter the root password. If you opened SSH with a HU Tool file, set the port to 31.",
          ],
          CHECK,
          INSTALL,
          ["\"{rebootBtn}\" düğmesine basın.", "Press \"{rebootBtn}\"."],
        ],
      },
      {
        title: ["Kurulumdan sonra", "After installing"],
        steps: [
          [
            "İlk açılışta 2 dakika kontağı kapatmayın. Ekranın altındaki kutu yeşile dönene kadar bekleyin, yoksa yeniden kurmanız gerekir.",
            "Leave the ignition on for 2 minutes after the first start. Wait until the box at the bottom of the screen turns green, or you will have to install again.",
          ],
          [
            "Telefonu arabanın USB girişine takın ve BACK düğmesini basılı tutun. CarPlay / Android Auto ekranı açılır.",
            "Plug the phone into the car's USB port and hold the BACK button. The CarPlay / Android Auto screen opens.",
          ],
          [
            "valinet paketinde telefonu bir kez seçin: OPTION > Settings > Connections.",
            "With the valinet package, tick your phone once: OPTION > Settings > Connections.",
          ],
          [
            "İlk bağlantı 3 dakika sürebilir. iPhone sorarsa \"Güven\"e dokunup şifrenizi girin.",
            "The first connection can take 3 minutes. If the iPhone asks, tap \"Trust\" and enter your code.",
          ],
        ],
      },
      {
        title: ["Paketi kaldırma", "Removing the package"],
        steps: [
          [
            "Kablo ve SSH varsa NBT sayfasında kurulu paketi seçin, \"{transportSsh}\" seçeneği görünüyorsa onu seçin ve 2. yoldaki gibi bağlanın. \"{probeBtn}\" düğmesine basın, onay kutusunu işaretleyin, \"{uninstallBtn}\" düğmesine basın, sonra üniteyi yeniden başlatın.",
            "With the cable and SSH, on the NBT page choose the installed package, select \"{transportSsh}\" if that choice is shown, and connect as in Way 2. Press \"{probeBtn}\", tick the confirmation box, press \"{uninstallBtn}\", then restart the head unit.",
          ],
          [
            "valinet paketini SSH olmadan arabadan da kaldırabilirsiniz: Ayarlar > Sistem > Uninstall. Sonra üniteyi yeniden başlatın.",
            "You can also remove the valinet package in the car, without SSH: Settings > System > Uninstall. Then restart the head unit.",
          ],
        ],
      },
    ],
    problems: [
      {
        problem: ["Müzik sesi gelmiyor", "No music"],
        answer: [
          "BACK düğmesini basılı tutun, OPTION > Settings > Sound > Playback method ayarını F3'ten Legacy (F6) seçeneğine alıp üniteyi yeniden başlatın. Bu bazı araç sahiplerinde işe yaradı. Bazı eski yazılımlarda yaramıyor, 2012 yazılımlı NBT'lerde müzik henüz çalışmıyor.",
          "Hold BACK, change OPTION > Settings > Sound > Playback method from F3 to Legacy (F6) and restart the head unit. This helped some owners. It does not help on some older software, and on an NBT with 2012 software music does not work yet.",
        ],
      },
      {
        problem: ["NBT_SSH.BIN'den sonra ConnectedDrive çalışmıyor", "ConnectedDrive stopped after NBT_SSH.BIN"],
        answer: [
          "HU Tool dosyası güvenlik duvarını kapatır ve ConnectedDrive'ı bozar. Önce \"{navSshOpen}\" sayfasında SSH'yi kalıcı yapın. Sonra NBT sayfasında 22 numaralı portla bağlanıp \"{checkBtn}\" düğmesine basın: uygulama sorunu bulursa altında düzeltmeyi sunar. Geri alınabilir.",
          "The HU Tool file switches the firewall off and breaks ConnectedDrive. First make SSH permanent on the \"{navSshOpen}\" page. Then connect on the NBT page over port 22 and press \"{checkBtn}\": if the app finds this problem, it offers the fix below. The fix can be undone.",
        ],
      },
      {
        problem: ["Menüde yok, BACK düğmesi bir şey açmıyor", "Nothing in the menu, and BACK opens nothing"],
        answer: [
          "REMOTE_HMI kodlamasını kontrol ettirin, üniteyi yeniden başlatın, olmazsa yeniden kurun. TERMINAL_UI'yi zorla açtırmayın.",
          "Have the REMOTE_HMI coding checked, restart the head unit, and install again if that does not help. Do not have TERMINAL_UI forced on.",
        ],
      },
      {
        problem: ["Güncellemeden sonra telefon bağlanmıyor", "The phone does not connect after an update"],
        answer: [
          "Yeni valinet sürümleri yalnızca seçtiğiniz telefonları kullanır. Telefonu takın, BACK düğmesini basılı tutun, OPTION > Settings > Connections altında Wired veya Wireless bölümünde telefonu bir kez işaretleyin.",
          "Newer valinet releases only use phones you have ticked. Plug the phone in, hold BACK, and tick it once under OPTION > Settings > Connections, in Wired or Wireless.",
        ],
      },
      {
        problem: ["CarPlay sürekli kopuyor", "CarPlay keeps dropping"],
        answer: [
          "Çoğu zaman kablodandır. iPhone'u güncelleyin. Orijinal veya başka bir veri kablosu deneyin: olabildiğince kısa, araya hub veya uzatma koymadan. Sürerse OPTION > Settings > Connections > Wired altında \"Limit supplied power for connected device\" seçeneğini işaretleyip telefonu yeniden takın. Bunlar araç sahiplerinin işine yarayanlardır.",
          "It is mostly the cable. Update the iPhone. Try the original or another data cable: as short as possible, with no hub or extension. If it goes on, tick \"Limit supplied power for connected device\" under OPTION > Settings > Connections > Wired and plug the phone in again. These are the things that helped owners.",
        ],
      },
      {
        problem: ["Yan veya üst görüş kamerası üniteyi yeniden başlatıyor", "The side view or top view camera restarts the head unit"],
        answer: [
          "Araç sahipleri bunu eski paket sürümlerinde bildirdi. Paketi güncelleyin ve kamerayı önce park halindeyken deneyin. Sorun sürerse CarPlay kuruluyken yan görüş düğmesini kullanmayın veya paketi kaldırın.",
          "Owners reported this with older package releases. Update the package and try the camera while parked first. If it still happens, do not use the side view button while CarPlay is installed, or remove the package.",
        ],
      },
      {
        problem: ["Kablosuz için hangi USB Wi-Fi adaptörü?", "Which USB Wi-Fi stick works for wireless?"],
        answer: [
          "valinet'in belgelerinde şunlar var: TP-Link Archer T3U, T3U Nano, T2U Nano, T2U v3, T2U Plus ve Mercusys MA30N. Archer T2U ve T3U Plus listede yok, adları benzese de içleri farklı.",
          "valinet's documentation lists these: TP-Link Archer T3U, T3U Nano, T2U Nano, T2U v3, T2U Plus and Mercusys MA30N. The Archer T2U and T3U Plus are not on the list: the names are similar, but the chip is another one.",
        ],
      },
      {
        problem: ["NBT_SSH.BIN belleği SSH'yi açmadı", "The NBT_SSH.BIN stick did not open SSH"],
        answer: [
          "Bellek takılı ve kontak açıkken 10 dakika bekleyin. Sonra belleği çıkarmadan üniteyi yeniden başlatın, 2 dakika sonra 31 numaralı portu deneyin. Bir araç sahibinde 30 dakika beklemek gerekmiş. Araç sahiplerine göre bazı NBT yazılımları bu belleği kabul etmiyor.",
          "Leave the stick in for 10 minutes with the ignition on. Then restart the head unit with the stick still in, and try port 31 after 2 minutes. One owner had to wait 30 minutes. Owners report that some NBT software does not take this stick.",
        ],
      },
      {
        problem: ["Güç düğmesi üniteyi yeniden başlatmıyor", "The power button does not restart the head unit"],
        answer: [
          "Bazı araçlarda bu düğme işe yaramıyor. Arabayı kilitleyin, anahtarı 10 ile 30 dakika uzakta tutun, sonra kontağı açın.",
          "In some cars this button does nothing. Lock the car, keep the key away for 10 to 30 minutes, then switch the ignition on.",
        ],
      },
      {
        problem: ["iDrive düzgün açılmıyor", "iDrive does not start properly"],
        answer: [
          "Telefonu çıkarın. NBT sayfasının sonundaki \"{offStickOpenBtn}\" ile acil durum USB belleği hazırlayın (içinde disable_aacp.txt adında boş bir dosya olan FAT32 bellek). Belleği araca takıp üniteyi yeniden başlatın. Bellek takılıyken paket çalışmaz. Bu sırada kodlama veya yazılım yüklemesi yapmayın.",
          "Unplug the phone. Make an emergency USB stick with \"{offStickOpenBtn}\" at the end of the NBT page (a FAT32 stick with an empty file named disable_aacp.txt). Plug it into the car and restart the head unit. The package stays off while the stick is in. Do not code or flash the car meanwhile.",
        ],
      },
      PROBLEM_CONNECTION_LOST_NBT,
    ],
    links: [
      {
        label: "Sorun giderme / Troubleshooting",
        url: "https://github.com/valinet/nbt-aacp/blob/main/docs/TROUBLESHOOTING.md",
      },
      { label: "valinet/nbt-aacp", url: "https://github.com/valinet/nbt-aacp#install" },
      { label: "JayJay3071/nbt-android-auto", url: "https://github.com/JayJay3071/nbt-android-auto#install" },
    ],
  },

  nbtevo: {
    warning: [
      "Önce FSC kodlarınızı yedekleyin. Bazı NBT EVO ünitelerinde kurulumdan sonra CarPlay ve navigasyon etkinleştirme kodları kayboldu. Bu uygulama yedek almaz. Yedeği E-Sys ile Expert Mode > FSC-Extended bölümünden alın ve güvenli bir yerde saklayın. Bu kodlar arabanıza aittir, kimseyle paylaşmayın. E-Sys'te StoreFSC ve StoreFSCCert'i kullanmayın, bunlar üniteye yazar. Adımlar rehberdeki \"FSC yedeği\" bağlantısındadır.",
      "Back up your FSC codes first. Some NBT EVO units lost their CarPlay and navigation activation codes after an installation. This app does not back them up. Use E-Sys, Expert Mode > FSC-Extended, and keep the backup somewhere safe. These codes belong to your car: never share them. Do not use StoreFSC or StoreFSCCert in E-Sys: they write to the head unit. The steps are behind the \"FSC backup\" link in the guide.",
    ],
    need: [
      NEED_ENET,
      [
        "FSC kodlarının ve kodlamanın yedeği.",
        "A backup of your FSC codes and coding.",
      ],
      [
        "Çalışan BMW CarPlay'i. CarPlay Advanced Settings arabaya CarPlay eklemez, var olan CarPlay'e ayarlar ekler. Android Auto paketi de CarPlay'in Wi-Fi ağını kullanır.",
        "BMW's own CarPlay, already working. CarPlay Advanced Settings does not add CarPlay to a car; it adds settings to the CarPlay you have. The Android Auto package uses CarPlay's Wi-Fi network too.",
      ],
      [
        "Menünün görünmesi için A4A (uygulamalar) kodlaması açık olmalı.",
        "The A4A (apps) coding must be active for the menu to appear.",
      ],
      [
        "Arabada kullanmak için telefonunuzdan internet paylaşımı. SSH açma aracı her açılışta internet ister.",
        "A phone hotspot for the car. The tool that opens SSH needs the internet every time you start it.",
      ],
    ],
    parts: [
      {
        title: HOME,
        steps: [
          [
            "NBT EVO sayfasını açıp Apple CarPlay veya Android Auto'yu seçin.",
            "Open the NBT EVO page and choose Apple CarPlay or Android Auto.",
          ],
          [
            "CarPlay Advanced Settings için programın önceden seçtiği sürümü bırakın. iDrive 6'da ve projenin listesinde olmayan iDrive 5 ünitelerinde, 2.0.0-rc.1'den eski sürümlerde açılış koruması yoktur: ünite sürekli yeniden başlarsa paket kendini kapatamaz. Program bu ünitelere böyle bir sürüm kurmaz.",
            "For CarPlay Advanced Settings, keep the release the app has selected. On iDrive 6, and on iDrive 5 units that are not on the project's list, releases older than 2.0.0-rc.1 have no startup protection: if the head unit keeps restarting, the package cannot switch itself off. The app does not install such a release on these units.",
          ],
          PRE_DOWNLOAD,
        ],
      },
      {
        title: CAR,
        steps: [
          PARK,
          PLUG_ENET,
          [
            "Bilgisayarı telefonunuzun internetine bağlayın. \"{navSshOpen}\" sayfasında \"{launchBavarianBtn}\" düğmesine basın.",
            "Connect the computer to your phone's hotspot. On the \"{navSshOpen}\" page press \"{launchBavarianBtn}\".",
          ],
          [
            "Açılan pencerede Car IP kutusunu boş bırakıp Enable SSH'ye basın. SSH, ünite yeniden başlayana kadar açık kalır.",
            "In the window that opens, leave Car IP empty and click Enable SSH. SSH stays open until the head unit restarts.",
          ],
          [
            "NBT EVO sayfasına dönün. \"{discoverBtn}\" düğmesine, sonra bulunan ünitenin yanındaki \"{useCandidate}\" düğmesine basın. Parolayı önce boş bırakın. Giriş reddedilirse paketin aşağıdaki sayfasına bakın.",
            "Go back to the NBT EVO page. Press \"{discoverBtn}\", then \"{useCandidate}\" next to the unit it finds. Leave the password empty at first. If the login is refused, see the package's page linked below.",
          ],
          CHECK,
          INSTALL,
          [
            "\"{rebootBtn}\" düğmesine bir kez basın. Üniteyi art arda yeniden başlatmayın.",
            "Press \"{rebootBtn}\" once. Do not restart the head unit again and again.",
          ],
        ],
      },
      {
        title: ["Kurulumdan sonra", "After installing"],
        steps: [
          [
            "CarPlay: Medya/Radyo > CarPlay Advanced Settings'i açın. İlk kurulumda bütün seçenekler kapalıdır, istediğinizi açın.",
            "CarPlay: open Media/Radio > CarPlay Advanced Settings. All options are off at first; turn on the ones you want.",
          ],
          [
            "Android Auto: Medya/Radyo > Android Auto'yu başlatın. Telefonu arabadan silip Bluetooth ile yeniden eşleştirmeniz gerekebilir.",
            "Android Auto: start Media/Radio > Android Auto. You may have to remove the phone from the car and pair it again over Bluetooth.",
          ],
          [
            "Android Auto için Mobil cihazlar bölümünde telefonun \"Ses\" seçeneği açık, \"Uygulamalar\" seçeneği kapalı olsun.",
            "For Android Auto, tick \"Audio\" for the phone under Mobile devices and leave \"Apps\" unticked.",
          ],
        ],
      },
      {
        title: ["Paketi kaldırma", "Removing the package"],
        steps: [
          [
            "SSH'yi yeniden açıp kurulumdaki gibi bağlanın. NBT EVO sayfasında paketi, sonra kurulu sürümü veya daha yenisini seçin. Eski bir sürümle kaldırmak dosya bırakabilir.",
            "Open SSH again and connect as for the installation. On the NBT EVO page choose the package, then the installed release or a newer one. Removing with an older release can leave files behind.",
          ],
          [
            "\"{probeBtn}\" düğmesine basın, onay kutusunu işaretleyin, \"{uninstallBtn}\", sonra \"{rebootBtn}\" düğmesine basın.",
            "Press \"{probeBtn}\", tick the confirmation box, press \"{uninstallBtn}\", then \"{rebootBtn}\".",
          ],
        ],
      },
    ],
    problems: [
      {
        problem: ["Ünite sürekli yeniden başlıyor", "The head unit keeps restarting"],
        answer: [
          "Yeniden başlatmayı denemeyi bırakın ve projenin sayfasında yardım isteyin. Art arda çökme kodların silinmesine yol açabilir.",
          "Stop restarting it and ask for help on the project's page. Repeated crashes may lead to lost activation codes.",
        ],
      },
      {
        problem: [
          "CarPlay veya navigasyon artık etkin değil",
          "CarPlay or navigation is no longer activated",
        ],
        answer: [
          "FSC kodları silinmiş olabilir. Üniteyi yeniden başlatıp durmayın. Aşağıdaki \"FSC yedeği\" bağlantısındaki adımları izleyin.",
          "The FSC codes may be gone. Do not keep restarting the head unit. Follow the steps behind the \"FSC\" link below.",
        ],
      },
      {
        problem: ["Yeniden başlattıktan sonra bağlanılamıyor", "No connection after a restart"],
        answer: [
          "Geçici SSH kapanmıştır. \"{navSshOpen}\" sayfasından yeniden açın.",
          "The temporary SSH access has closed. Open it again on the \"{navSshOpen}\" page.",
        ],
      },
      {
        problem: ["Android Auto \"Connecting\" yazısında kalıyor", "Android Auto stays on \"Connecting\""],
        answer: [
          "iDrive'da telefonun \"Ses\" seçeneğini açın, olmazsa telefonu yeniden eşleştirin. AAIDrive kuruluysa kaldırın.",
          "Tick \"Audio\" for the phone in iDrive, and pair the phone again if that does not help. Remove AAIDrive if it is installed.",
        ],
      },
      PROBLEM_CONNECTION_LOST,
    ],
    links: [
      { label: "FSC yedeği / FSC backup", url: "https://github.com/st1ng/nbtevo-carplay-advanced/issues/122" },
      { label: "CarPlay Advanced Settings", url: "https://github.com/st1ng/nbtevo-carplay-advanced#prerequisites" },
      {
        label: "Android Auto (NBT-AAD)",
        url: "https://github.com/Sq00ky/Supra-iDrive6-Android-Auto/blob/main/install.md",
      },
    ],
  },

  nbtevo_id4: {
    warning: [
      "Bu paket yeni ve az sayıda arabada denendi. Arabanız geri vitesteyken CarPlay veya Android Auto başlarsa telefonun görüntüsü geri görüş kamerasını örtebilir. Kameraya güvenmeyin, önce park hâlinde deneyin.",
      "This package is new and was tried in few cars. If CarPlay or Android Auto starts while the car is in reverse, the phone's picture can cover the reversing camera. Do not rely on the camera, and try it while parked first.",
    ],
    need: [
      NEED_ENET,
      [
        "iDrive 4 yazılımlı bir NBT EVO. Yazılımı \"NBTevo_E16202A\" gibi bir ad taşır. Program bağlanınca kendisi denetler.",
        "An NBT EVO with iDrive 4 software, with a name such as \"NBTevo_E16202A\". The app checks this itself when it connects.",
      ],
      [
        "Ünitede açık SSH ve root parolası. Paket SSH'yi açmaz. SSH kapalıysa \"{navSshOpen}\" sayfasındaki \"{launchBavarianBtn}\" (Seçenek A, geçici) SSH'yi yeniden başlatmaya kadar açar. Geliştiricisi kalıcı bir şey yazmadığını söylüyor, ama iDrive 4'te çalıştığı doğrulanmadı. Kalıcı araç (Seçenek B) iDrive 4'te kullanılamaz.",
        "SSH open on the head unit, and its root password. The package does not open SSH. If it is closed, the \"{launchBavarianBtn}\" option (A, temporary) on the \"{navSshOpen}\" page opens it until the next restart. Its developer says that nothing is stored on the unit, but nobody has confirmed that it works on iDrive 4. The permanent tool (option B) cannot be used on iDrive 4.",
      ],
      [
        "Apple CarPlay için ünitede Apple çipi olmalı. Program görmezse söyler. Android Auto çipsiz çalışır.",
        "For Apple CarPlay the head unit needs its Apple chip. The app tells you if it does not see one. Android Auto works without it.",
      ],
    ],
    parts: [
      {
        title: HOME,
        steps: [
          [
            "\"{navNbtevoId4}\" sayfasını açın. Paket hem CarPlay'i hem Android Auto'yu kurar. En yeni sürümü bırakın, 1.7.1'den eskiler kurulmaz.",
            "Open the \"{navNbtevoId4}\" page. The package installs both CarPlay and Android Auto. Keep the newest release; those before 1.7.1 are not installed.",
          ],
          PRE_DOWNLOAD,
        ],
      },
      {
        title: CAR,
        steps: [
          PARK,
          PLUG_ENET,
          [
            "\"{discoverBtn}\" düğmesine, sonra bulunan ünitenin yanındaki \"{useCandidate}\" düğmesine basın ve root parolasını yazın.",
            "Press \"{discoverBtn}\", then \"{useCandidate}\" next to the unit it finds, and type the root password.",
          ],
          CHECK,
          [
            "Program yazılımınızın projenin listesinde olmadığını söylerse paket orada çalışmayabilir. Yalnızca bunu kabul ediyorsanız kurun.",
            "If the app says that the project has not listed your software yet, the package may not work on it. Install only if you accept that.",
          ],
          INSTALL,
          [
            "\"{rebootBtn}\" düğmesine bir kez basın. Ekran yaklaşık bir dakika kararır.",
            "Press \"{rebootBtn}\" once. The screen goes dark for about a minute.",
          ],
        ],
      },
      {
        title: ["Kurulumdan sonra", "After installing"],
        steps: [
          [
            "Telefonu arabayla Bluetooth üzerinden eşleştirin. Android Auto bunu kabloyla da ister.",
            "Pair the phone with the car over Bluetooth. Android Auto needs this with a cable too.",
          ],
          [
            "Multimedya menüsünde Android Auto veya Apple CarPlay'i seçin, sonra Open satırına basın.",
            "In the Multimedia menu choose Android Auto or Apple CarPlay, then Open.",
          ],
          [
            "Kablosuz için telefonda Wi-Fi'ı açın. Kablo için menüde Connection satırını Wired (USB) yapın, Restart'a basın ve telefonu takın.",
            "Without a cable, turn on Wi-Fi on the phone. With a cable, set Connection to Wired (USB) in the menu, press Restart, then plug the phone in.",
          ],
        ],
      },
      {
        title: ["Güncelleme ve kaldırma", "Updating and removing"],
        steps: [
          [
            "Güncellemek için yeni sürümü seçip \"{installBtn}\" düğmesine basın. Arabadaki ayarlarınız kalır.",
            "To update, choose the new release and press \"{installBtn}\". Your settings in the car are kept.",
          ],
          [
            "Kaldırmak için bağlanın, \"{probeBtn}\", sonra \"{uninstallBtn}\" düğmesine basın. Arabanın kendi Wi-Fi ayarları önce geri konur, paketin ayarları silinir. Menüler yeniden başlatınca kaybolur.",
            "To remove it, connect, press \"{probeBtn}\", then \"{uninstallBtn}\". The car's own Wi-Fi settings are put back first, and the settings of the package are deleted. The menu entries go with the next restart.",
          ],
        ],
      },
    ],
    problems: [
      {
        problem: ["Program diskin dolu olduğunu söylüyor", "The app says that the disk is full"],
        answer: [
          "Navigasyonun kaydettiği yolculuklar diski doldurmuş olabilir. Orada bir şey silmeden önce projenin sayfasında sorun.",
          "Trips that the navigation has recorded may fill it. Ask on the project's page before you delete anything there.",
        ],
      },
      {
        problem: ["Telefon bağlanmıyor", "The phone does not connect"],
        answer: [
          "Paketin menüsünde Restart'a basın. Olmazsa telefonu arabadan, arabayı telefondan silip yeniden eşleştirin.",
          "Press Restart in the menu of the package. If that does not help, delete the phone in the car and the car on the phone, and pair them again.",
        ],
      },
      {
        problem: ["Yeniden başlattıktan sonra bağlanılamıyor", "No connection after a restart"],
        answer: [
          "SSH bazı ünitelerde yeniden başlatınca kapanır. Program ancak SSH yeniden açılınca bağlanır.",
          "On some units SSH closes with a restart. The app can connect again only when SSH is open.",
        ],
      },
      PROBLEM_CONNECTION_LOST,
    ],
    links: [
      { label: "cars-done/NBT-EVO-ID4-AACP", url: "https://github.com/cars-done/NBT-EVO-ID4-AACP#readme" },
      { label: "INSTALL.md", url: "https://github.com/cars-done/NBT-EVO-ID4-AACP/blob/main/INSTALL.md" },
    ],
  },

  cic: {
    warning: [
      "CIC HIGH paketleri, kendi sertifika ve anahtar dosyalarınız olmadan kurulamaz. Uygulama bu dosyaları vermez, paketin içinden çıkanları da kullanmaz. Elinizde yoksa başlamadan önce projelerin sayfalarını okuyun.",
      "CIC HIGH packages cannot be installed without your own certificate and key files. The app does not supply them and does not use the ones inside a package. If you do not have them, read the projects' pages before you start.",
    ],
    need: [
      ["İçi boş, FAT32 bir USB bellek.", "An empty FAT32 USB stick."],
      [
        "Sertifika ve anahtar: CarPlay için certificate.p7b ve identity.pk8, Android Auto için AAHU.CRT ve AAHU.KEY.",
        "Certificate and key: certificate.p7b and identity.pk8 for CarPlay, AAHU.CRT and AAHU.KEY for Android Auto.",
      ],
      [
        "Araçta REMOTE_HMI kodlaması açık olmalı, CarPlay için SVS de. BMW Apps'siz gelen araçlarda A4A, A4A_REMOTE_APPS, TERMINAL_UI ve CONNECTED_DRIVE da gerekebilir. Kodlama bilen biri açabilir.",
        "REMOTE_HMI must be active in the car's coding, and SVS too for CarPlay. Cars that came without BMW Apps may also need A4A, A4A_REMOTE_APPS, TERMINAL_UI and CONNECTED_DRIVE. Someone who codes BMWs can turn them on.",
      ],
      NEED_DATA_CABLE,
    ],
    parts: [
      {
        title: HOME,
        steps: [
          [
            "CIC HIGH sayfasını açın, paketi ve sürümü seçin.",
            "Open the CIC HIGH page and choose the package and the release.",
          ],
          [
            "Sertifika ve anahtar dosyalarınızı seçin. CarPlay araçta zaten kuruluysa ve yalnızca güncelliyorsanız dosya gerekmez: \"{cicModeUpdate}\" seçeneğini seçin.",
            "Select your certificate and key files. If CarPlay is already in the car and you only update it, no files are needed: choose \"{cicModeUpdate}\".",
          ],
          [
            "USB belleği seçin, onay kutusunu işaretleyip \"{prepareCicUsbBtn}\" düğmesine basın. Bitince \"{usbEjectBtn}\"ı seçin.",
            "Choose the USB stick, tick the confirmation box and press \"{prepareCicUsbBtn}\". When it is done, select \"{usbEjectBtn}\".",
          ],
        ],
      },
      {
        title: CAR,
        steps: [
          PARK,
          [
            "iDrive tamamen açılana kadar bekleyin, sonra belleği torpido gözündeki USB girişine takın. Kol dayama yerindeki giriş bazı araçlarda çalışmaz.",
            "Wait until iDrive has fully started, then plug the stick into the USB port in the glovebox. The armrest port does not work in some cars.",
          ],
          [
            "Ekranda bir menü çıkarsa kurulumu iDrive düğmesiyle seçin. Ünite kendiliğinden yeniden başlayana kadar belleği çıkarmayın.",
            "If a menu appears on the screen, choose the installation with the iDrive knob. Leave the stick in until the head unit restarts by itself.",
          ],
        ],
      },
      {
        title: ["Kurulumdan sonra", "After installing"],
        steps: [
          [
            "Belleği çıkarın, telefonu torpido gözündeki USB girişine takın.",
            "Take the stick out and plug the phone into the USB port in the glovebox.",
          ],
          [
            "CD/Multimedya menüsünden Android Auto veya CarPlay'i açıp Connect'i seçin.",
            "Open Android Auto or CarPlay in the CD/Multimedia menu and select Connect.",
          ],
          [
            "Bir sorun olursa belleği bilgisayara takıp \"{cicReadLogsBtn}\" düğmesine basın.",
            "If something went wrong, plug the stick into the computer and press \"{cicReadLogsBtn}\".",
          ],
        ],
      },
      {
        title: ["Paketi kaldırma", "Removing the package"],
        steps: [
          [
            "İçi boş, FAT32 bir USB bellek kullanın; sertifika gerekmez. CIC HIGH sayfasında paketi ve sürümü seçin, \"{cicModeUninstall}\" seçeneğini ve belleği seçin. Onay kutusunu işaretleyip \"{prepareCicUsbBtn}\" düğmesine basın, bitince \"{usbEjectBtn}\"ı seçin.",
            "Use an empty FAT32 stick; no certificate is needed. On the CIC HIGH page choose the package and the release, then \"{cicModeUninstall}\" and the stick. Tick the confirmation box and press \"{prepareCicUsbBtn}\". When it is done, select \"{usbEjectBtn}\".",
          ],
          [
            "iDrive tamamen açıldıktan sonra belleği torpido gözündeki USB girişine takın. Ekranda menü çıkarsa \"Uninstall CarPlay\"i seçin. Ünite kendiliğinden yeniden başlayana kadar belleği çıkarmayın.",
            "After iDrive has fully started, plug the stick into the USB port in the glovebox. If a menu appears, choose \"Uninstall CarPlay\". Leave the stick in until the head unit restarts by itself.",
          ],
        ],
      },
    ],
    problems: [
      {
        problem: ["\"Unsupported Version\" yazıyor", "It says \"Unsupported Version\""],
        answer: [
          "Ünitenizin yazılım sürümü henüz desteklenmiyor. Projenin sayfasında desteklenen sürümlere bakın.",
          "Your head unit's software build is not supported yet. See the supported builds on the project's page.",
        ],
      },
      {
        problem: ["USB belleği takınca hiçbir şey olmuyor", "Nothing happens when the stick is plugged in"],
        answer: [
          "Torpido gözündeki girişi kullanın, belleğin FAT32 olduğunu kontrol edin ve iDrive tamamen açıldıktan sonra takın.",
          "Use the glovebox port, check that the stick is FAT32, and plug it in after iDrive has fully started.",
        ],
      },
      {
        problem: ["Kuruldu ama menüde görünmüyor", "It is installed but not in the menu"],
        answer: ["REMOTE_HMI kodlaması kapalıdır, açtırın.", "The REMOTE_HMI coding is off. Have it turned on."],
      },
      {
        problem: ["Telefon şarj oluyor ama CarPlay başlamıyor", "The phone charges but CarPlay does not start"],
        answer: [
          "Başka bir veri kablosu deneyin, telefonun kilidini açık tutun ve \"Güven\" sorusunu 1-2 dakika bekleyin.",
          "Try another data cable, keep the phone unlocked and give the \"Trust\" question a minute or two.",
        ],
      },
    ],
    links: [
      { label: "Apple CarPlay (FAQ)", url: "https://github.com/wdijahah/bmw-cic-mmi/blob/main/FAQ.md" },
      { label: "Android Auto", url: "https://github.com/josemalm32/bmw-cic-androidauto#installation" },
    ],
  },
};

/** Words a first-time user meets on the pages of this app. */
export const GLOSSARY: ReadonlyArray<{ word: GuideText; meaning: GuideText }> = [
  {
    word: ["ENET kablosu", "ENET cable"],
    meaning: [
      "Arabanın OBD soketini bilgisayarın ağ girişine bağlayan kablo.",
      "A cable from the car's OBD socket to the computer's network port.",
    ],
  },
  {
    word: ["OBD soketi", "OBD socket"],
    meaning: [
      "Servisin arıza okuyucu taktığı soket. Sürücü tarafında, direksiyonun altındadır.",
      "The socket a workshop plugs its diagnostic tool into. It is on the driver's side, under the steering wheel.",
    ],
  },
  {
    word: ["SSH", "SSH"],
    meaning: [
      "Üniteye bilgisayardan bağlanma yolu. Çoğu araçta fabrikadan kapalı gelir.",
      "The way a computer logs in to the head unit. It is closed from the factory in most cars.",
    ],
  },
  {
    word: ["Root parolası", "Root password"],
    meaning: [
      "SSH ile girişte sorulan parola. Telefonunuzun veya BMW hesabınızın parolası değildir. Bilmiyorsanız SSH'yi açan kişiye sorun.",
      "The password SSH asks for. It is not your phone's or your BMW account's password. If you do not know it, ask whoever opened SSH.",
    ],
  },
  {
    word: ["Kodlama", "Coding"],
    meaning: [
      "Arabanın gizli ayarlarını E-Sys veya BimmerCode gibi bir programla değiştirmek. Bu uygulama kodlama yapmaz.",
      "Changing the car's hidden settings with a tool such as E-Sys or BimmerCode. This app does not code.",
    ],
  },
  {
    word: ["FSC kodu", "FSC code"],
    meaning: [
      "CarPlay ve navigasyon gibi özellikleri o arabada açan BMW etkinleştirme kodu.",
      "BMW's activation code that unlocks features such as CarPlay and navigation in that one car.",
    ],
  },
  {
    word: ["FAT32", "FAT32"],
    meaning: [
      "USB belleğin biçimi. Belleği bilgisayarda FAT32 olarak biçimlendirmek içindeki her şeyi siler.",
      "The format of a USB stick. Formatting a stick as FAT32 on your computer erases everything on it.",
    ],
  },
];
