import type { UnitFamily } from "./api";

/**
 * Text of the How to Install page, as [Turkish, English, German].
 *
 * `{key}` stands for the label with that key in `i18n.ts`, so the guide always names buttons as they
 * appear on screen. Facts come from the packages' own documentation; keep them in step with it.
 */
export type GuideText = readonly [tr: string, en: string, de: string];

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

const HOME: GuideText = ["Evde (internet varken)", "At home (with internet)", "Zu Hause (mit Internet)"];
const CAR: GuideText = ["Arabada", "In the car", "Im Auto"];

const PARK: GuideText = [
  "Arabayı P konumuna alın, kontağı açın. Akü dolu olsun, varsa şarj cihazı bağlayın. İş bitene kadar kontağı kapatmayın.",
  "Put the car in P and switch the ignition on. The battery must be well charged; connect a charger if you have one. Leave the ignition on until you are done.",
  "Stell das Auto auf P und schalte die Zündung ein. Die Batterie muss gut geladen sein; schließ ein Ladegerät an, wenn du eins hast. Lass die Zündung an, bis du fertig bist.",
];
const PLUG_ENET: GuideText = [
  "ENET kablosunun bir ucunu direksiyonun altındaki OBD soketine, diğerini bilgisayara takın. VPN açıksa kapatın.",
  "Plug the ENET cable into the OBD socket under the steering wheel and into your computer. Turn off any VPN.",
  "Steck das ENET-Kabel in die OBD-Buchse unter dem Lenkrad und in deinen Computer. Schalte ein VPN aus.",
];
const PRE_DOWNLOAD: GuideText = [
  "Bir sürümün yanındaki \"{preDownloadBtn}\" düğmesine basın. \"{badgeCached}\" yazısı çıkınca hazırdır.",
  "Press \"{preDownloadBtn}\" next to a release. It is ready when \"{badgeCached}\" appears.",
  "Drück \"{preDownloadBtn}\" neben einer Version. Sie ist bereit, wenn \"{badgeCached}\" erscheint.",
];
const CHECK: GuideText = [
  "\"{probeBtn}\" düğmesine basın. Bu adım yalnızca okur. \"{badgeMatch}\" yazarsa devam edin.",
  "Press \"{probeBtn}\". This only reads. Continue if it says \"{badgeMatch}\".",
  "Drück \"{probeBtn}\". Das liest nur. Mach weiter, wenn \"{badgeMatch}\" steht.",
];
const INSTALL: GuideText = [
  "Onay kutusunu işaretleyip \"{installBtn}\" düğmesine basın. Başarı mesajını görene kadar kabloya ve kontağa dokunmayın.",
  "Tick the confirmation box and press \"{installBtn}\". Leave the cable and the ignition alone until you see the success message.",
  "Setz das Bestätigungshäkchen und drück \"{installBtn}\". Fass Kabel und Zündung nicht an, bis du die Erfolgsmeldung siehst.",
];
const NEED_ENET: GuideText = [
  "ENET kablosu. Bilgisayarınızda ağ girişi yoksa USB ağ adaptörü de gerekir.",
  "An ENET cable. If your computer has no network port, also a USB network adapter.",
  "Ein ENET-Kabel. Hat dein Computer keinen Netzwerkanschluss, zusätzlich einen USB-Netzwerkadapter.",
];
const NEED_DATA_CABLE: GuideText = [
  "Telefon için veri taşıyan, kısa ve sağlam bir USB kablosu. Yalnızca şarj eden kablo çalışmaz.",
  "A short, good USB cable that carries data for the phone. A charge-only cable does not work.",
  "Ein kurzes, gutes USB-Kabel, das Daten fürs Telefon überträgt. Ein reines Ladekabel funktioniert nicht.",
];
const PROBLEM_NOT_FOUND: GuideText = ["Ünite bulunamıyor", "The head unit is not found", "Die Headunit wird nicht gefunden"];
const PROBLEM_CONNECTION_LOST = {
  problem: ["Kurulum sırasında bağlantı koptu", "The connection dropped during the installation", "Die Verbindung ist während der Installation abgebrochen"],
  answer: [
    "Kurulum yarım kalmış olabilir, üniteyi yeniden başlatmayın. Kabloyu düzeltip 5 dakika bekleyin, \"{probeBtn}\" düğmesine basın ve paketi yeniden kurun. Hata sürerse üniteyi yeniden başlatmadan projenin sayfasında sorun.",
    "The installation may be half done, so do not restart the head unit. Fix the cable, wait 5 minutes, press \"{probeBtn}\" and install again. If it still fails, ask on the project's page before you restart.",
    "Die Installation kann halb fertig sein, starte die Headunit deshalb nicht neu. Bring das Kabel in Ordnung, warte 5 Minuten, drück \"{probeBtn}\" und installiere erneut. Klappt es weiter nicht, frag auf der Seite des Projekts, bevor du neu startest.",
  ],
} as const;
/** On NBT the app goes on by itself while a staged package is sent, and nothing uses its files before the end. */
const PROBLEM_CONNECTION_LOST_NBT = {
  problem: PROBLEM_CONNECTION_LOST.problem,
  answer: [
    "Kontağı kapatmayın ve kabloyu yeniden takın. valinet paketinin dosyaları gönderilirken koptuysa program üniteyi 3 dakikaya kadar bekler ve kaldığı yerden kendisi sürdürür. Program hata gösterirse üniteyi yeniden başlatmayın: 5 dakika bekleyin, \"{probeBtn}\" düğmesine basın ve paketi yeniden kurun. Hata sürerse üniteyi yeniden başlatmadan projenin sayfasında sorun.",
    "Leave the ignition on and plug the cable back in. If it dropped while the files of a valinet package were being sent, the app waits up to 3 minutes for the head unit and goes on by itself. If the app shows an error, do not restart the head unit: wait 5 minutes, press \"{probeBtn}\" and install again. If it still fails, ask on the project's page before you restart.",
    "Lass die Zündung an und steck das Kabel wieder ein. Ist die Verbindung abgebrochen, während die Dateien eines valinet-Pakets gesendet wurden, wartet die App bis zu 3 Minuten auf die Headunit und macht von selbst weiter. Zeigt die App einen Fehler, starte die Headunit nicht neu: warte 5 Minuten, drück \"{probeBtn}\" und installiere erneut. Klappt es weiter nicht, frag auf der Seite des Projekts, bevor du neu startest.",
  ],
} as const;
/** iDriveDeck comes from others. This app opens its installer and can remove nothing of it. */
const PROBLEM_IDRIVEDECK = {
  problem: ["iDriveDeck menüleri kaldırdıktan sonra da duruyor", "The iDriveDeck menus stay after a removal", "Die Menüs von iDriveDeck bleiben nach dem Entfernen"],
  answer: [
    "Bu uygulama yalnızca kendi kurduğu paketleri kaldırır. iDriveDeck'i kendi kurulum programıyla kaldırın. Onu \"{navExtraApps}\" sayfasından açabilirsiniz.",
    "This app removes only the packages that it installs. Remove iDriveDeck with its own installer. You can open that on the \"{navExtraApps}\" page.",
    "Diese App entfernt nur die Pakete, die sie installiert. Entferne iDriveDeck mit seinem eigenen Installationsprogramm. Du kannst es auf der Seite \"{navExtraApps}\" öffnen.",
  ],
} as const;
/** On EntryNav2 the job runs on the head unit by itself, for CarPlay and for Android Auto. */
const PROBLEM_CONNECTION_LOST_ENTRYNAV2 = {
  problem: PROBLEM_CONNECTION_LOST.problem,
  answer: [
    "Ünite kurulumu kendi başına sürdürür. Kontağı kapatmayın, üniteyi yeniden başlatmayın, kabloyu yeniden takın: program kendisi yeniden bağlanır. Program vazgeçerse kontağı 5 dakika daha açık tutun, sonra yeniden bağlanıp \"{probeBtn}\" düğmesine basın ve paketi yeniden kurun. Bağlantı dosyalar daha gönderilirken koptuysa da yeniden kurmak doğrudur.",
    "The head unit goes on with the installation by itself. Leave the ignition on, do not restart the head unit, and plug the cable back in: the app reconnects by itself. If the app gives up, keep the ignition on for 5 more minutes, then connect again, press \"{probeBtn}\" and install again. Installing again is also right if the connection dropped while files were still being sent.",
    "Die Headunit macht die Installation von selbst weiter. Lass die Zündung an, starte die Headunit nicht neu und steck das Kabel wieder ein: die App verbindet sich von selbst neu. Gibt die App auf, lass die Zündung noch 5 Minuten an, verbinde dich dann erneut, drück \"{probeBtn}\" und installiere erneut. Neu installieren ist auch richtig, wenn die Verbindung abgebrochen ist, während noch Dateien gesendet wurden.",
  ],
} as const;

export const GUIDES: Record<UnitFamily, UnitGuide> = {
  entrynav2: {
    need: [
      NEED_ENET,
      [
        "Ünitede açık SSH ve root parolası. Bu uygulama EntryNav2'de SSH açamaz ve parolayı veremez.",
        "Open SSH on the head unit and its root password. This app cannot open SSH on EntryNav2 and cannot supply the password.",
        "Offenes SSH auf der Headunit und ihr Root-Passwort. Diese App kann SSH auf EntryNav2 nicht öffnen und das Passwort nicht liefern.",
      ],
      [
        "SSH kapalıysa önce BMW kodlaması yapan birine açtırın. NBT ve NBT EVO için olan SSH araçları EntryNav2'de çalışmaz, denemeyin.",
        "If SSH is closed, have someone who codes BMWs open it first. The SSH tools for NBT and NBT EVO do not work on EntryNav2, so do not try them.",
        "Ist SSH zu, lass es zuerst von jemandem öffnen, der BMWs codiert. Die SSH-Werkzeuge für NBT und NBT EVO funktionieren auf EntryNav2 nicht, also probier sie nicht.",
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
            "Öffne die EntryNav2-Seite und wähle Apple CarPlay oder Android Auto.",
          ],
          [
            "Günlük kullanım için yanında \"{badgePrerelease}\" veya \"{channelBeta}\" yazmayan bir sürüm seçin. CarPlay test sürümünde park sensörleri ekrana kendiliğinden gelmeyebilir, onlara güvenmeyin.",
            "For daily use, choose a release that is not marked \"{badgePrerelease}\" or \"{channelBeta}\". With the CarPlay test version, the parking sensors may not come up by themselves, so do not rely on them.",
            "Für den Alltag wähle eine Version, die nicht mit \"{badgePrerelease}\" oder \"{channelBeta}\" markiert ist. Bei der CarPlay-Testversion kommen die Parksensoren vielleicht nicht von selbst, verlass dich also nicht darauf.",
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
            "Drück \"{discoverBtn}\", dann \"{useCandidate}\" neben der gefundenen Headunit. Wird nichts gefunden, tippe 169.254.1.0 als Adresse. Gib dann das Root-Passwort ein.",
          ],
          CHECK,
          INSTALL,
          [
            "\"{rebootBtn}\" düğmesine basın. Ekran yaklaşık 3 dakika siyah kalabilir, bu normaldir.",
            "Press \"{rebootBtn}\". The screen can stay black for about 3 minutes. This is normal.",
            "Drück \"{rebootBtn}\". Der Bildschirm kann etwa 3 Minuten schwarz bleiben. Das ist normal.",
          ],
        ],
      },
      {
        title: ["Apple CarPlay'i ilk kez açma", "Opening Apple CarPlay for the first time", "Apple CarPlay zum ersten Mal öffnen"],
        steps: [
          [
            "Ses için iPhone'u arabanın Bluetooth'uyla eşleştirin.",
            "For sound, pair the iPhone with the car's Bluetooth.",
            "Für den Ton kopple das iPhone mit dem Bluetooth des Autos.",
          ],
          [
            "iDrive'da Medya > Apple CarPlay'i açın. \"USB cable instead of wireless\" seçeneğini açıp iPhone'u kabloyla takın.",
            "In iDrive open Media > Apple CarPlay. Turn on \"USB cable instead of wireless\" and plug in the iPhone.",
            "Öffne in iDrive Medien > Apple CarPlay. Schalte \"USB cable instead of wireless\" ein und steck das iPhone an.",
          ],
          ["\"Start Apple CarPlay\"i seçin.", "Select \"Start Apple CarPlay\".", "Wähle \"Start Apple CarPlay\"."],
        ],
      },
      {
        title: ["Android Auto'yu ilk kez açma", "Opening Android Auto for the first time", "Android Auto zum ersten Mal öffnen"],
        steps: [
          [
            "iDrive'da Medya > Android Auto > \"Start Android Auto\"yu seçin.",
            "In iDrive select Media > Android Auto > \"Start Android Auto\".",
            "Wähle in iDrive Medien > Android Auto > \"Start Android Auto\".",
          ],
          [
            "Telefonu arabanın Bluetooth'uyla eşleştirin ve telefonda çıkan izni onaylayın.",
            "Pair the phone with the car's Bluetooth and accept the car on the phone.",
            "Kopple das Telefon mit dem Bluetooth des Autos und bestätige das Auto auf dem Telefon.",
          ],
          [
            "Telefon daha önce eşleştirilmişse arabadan silin, Android Auto açıkken yeniden eşleştirin.",
            "If the phone was paired before, remove it from the car and pair it again while Android Auto is running.",
            "War das Telefon schon gekoppelt, lösch es aus dem Auto und kopple es erneut, während Android Auto läuft.",
          ],
          [
            "Ünitenizde Wi-Fi yoksa başlatmadan önce \"USB cable instead of wireless\" seçeneğini açıp telefonu kabloyla takın.",
            "If your head unit has no Wi-Fi, turn on \"USB cable instead of wireless\" before you start and plug in the phone.",
            "Hat deine Headunit kein Wi-Fi, schalte vor dem Start \"USB cable instead of wireless\" ein und steck das Telefon an.",
          ],
        ],
      },
      {
        title: ["Güncelleme ve kaldırma", "Updating and removing", "Aktualisieren und entfernen"],
        steps: [
          [
            "Android Auto'yu güncellemeden veya kaldırmadan önce iDrive'da Medya > Android Auto > \"Stop Android Auto\"yu seçin.",
            "Before you update or remove Android Auto, stop it in iDrive: Media > Android Auto > \"Stop Android Auto\".",
            "Bevor du Android Auto aktualisierst oder entfernst, stoppe es in iDrive: Medien > Android Auto > \"Stop Android Auto\".",
          ],
          [
            "CarPlay 0.4.2-beta.6 veya daha yeniyse arabadaki CarPlay menüsünden USB bellekle güncelleyin. Ayarlarınız silinmez.",
            "If you have CarPlay 0.4.2-beta.6 or newer, update with a USB stick from the CarPlay menu in the car. Your settings are kept.",
            "Hast du CarPlay 0.4.2-beta.6 oder neuer, aktualisiere mit einem USB-Stick aus dem CarPlay-Menü im Auto. Deine Einstellungen bleiben erhalten.",
          ],
          [
            "Bu uygulamayla güncellemek için yeni sürümü seçip kurun. CarPlay ayarlarınız ve telefon eşleştirmeleriniz silinmez.",
            "To update with this app, choose the new release and install it. Your CarPlay settings and phone pairings are kept.",
            "Zum Aktualisieren mit dieser App wähle die neue Version und installiere sie. Deine CarPlay-Einstellungen und Telefonkopplungen bleiben erhalten.",
          ],
          [
            "Kaldırmak için kurulumdaki gibi bağlanıp CarPlay veya Android Auto'yu seçin. \"{probeBtn}\" düğmesine basın, onay kutusunu işaretleyin, \"{uninstallBtn}\", sonra \"{rebootBtn}\" düğmesine basın.",
            "To remove, connect as for the installation and choose CarPlay or Android Auto. Press \"{probeBtn}\", tick the confirmation box, press \"{uninstallBtn}\", then \"{rebootBtn}\".",
            "Zum Entfernen verbinde dich wie bei der Installation und wähle CarPlay oder Android Auto. Drück \"{probeBtn}\", setz das Bestätigungshäkchen, drück \"{uninstallBtn}\", dann \"{rebootBtn}\".",
          ],
          [
            "İki paket de kuruluysa bu adımı her biri için ayrı ayrı yapın. CarPlay'i kaldırmak telefon eşleştirmelerini siler.",
            "If both packages are installed, do this once for each. Removing CarPlay erases its phone pairings.",
            "Sind beide Pakete installiert, mach das einmal für jedes. Das Entfernen von CarPlay löscht dessen Telefonkopplungen.",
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
          "Prüf Kabel und Zündung, tippe 169.254.1.0 als Adresse und versuch es erneut.",
        ],
      },
      PROBLEM_CONNECTION_LOST_ENTRYNAV2,
      PROBLEM_IDRIVEDECK,
      {
        problem: ["Medya menüsünde görünmüyor", "It does not appear in the Media menu", "Es erscheint nicht im Medien-Menü"],
        answer: [
          "Önce üniteyi yeniden başlatın. Yine yoksa araçta BMW uygulamaları kodlamayla kapalı olabilir (A4A, A4A_REMOTE_APPS, REMOTE_HMI). Kodlama bilen birine sorun.",
          "Restart the head unit first. If it is still missing, BMW apps may be switched off in the car's coding (A4A, A4A_REMOTE_APPS, REMOTE_HMI). Ask someone who codes BMWs.",
          "Starte zuerst die Headunit neu. Fehlt es weiter, können BMW-Apps in der Codierung des Autos aus sein (A4A, A4A_REMOTE_APPS, REMOTE_HMI). Frag jemanden, der BMWs codiert.",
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
        "REMOTE_HMI muss in der Codierung des Autos aktiv sein. Ohne das erscheint das installierte Paket nicht. Jemand, der BMWs codiert, kann es mit E-Sys einschalten. Lass zuerst die alte Codierung sichern.",
      ],
      [
        "TERMINAL_UI her ünitede yoktur ve araç sahiplerine göre CarPlay onsuz da çalışıyor. valinet onu olduğu gibi bırakmayı öneriyor, JayJay3071 belgeleri ise varsa açık olmasını istiyor. Kodlama programı kabul etmiyorsa asla zorlamayın: bazı araçlarda ekran karardı ve eski kodlamayı geri yüklemek gerekti.",
        "Not every unit has TERMINAL_UI, and owners report that CarPlay works without it. valinet advises leaving it as it is; JayJay3071's documentation wants it active if the unit has it. If the coding tool refuses it, never force it: in some cars the screen went black and the old coding had to be restored.",
        "Nicht jede Headunit hat TERMINAL_UI, und Besitzer berichten, dass CarPlay auch ohne läuft. valinet rät, es so zu lassen; die Dokumentation von JayJay3071 will es aktiv, wenn die Headunit es hat. Lehnt das Codierwerkzeug es ab, erzwinge es niemals: bei manchen Autos wurde der Bildschirm schwarz und die alte Codierung musste zurückgespielt werden.",
      ],
      [
        "USB yolu için: içi boş, FAT32 bir USB bellek. SSH gerekmez, ama bu yol yeni ve az araçta denendi.",
        "For the USB way: an empty FAT32 USB stick. No SSH needed, but this way is new and tried in few cars.",
        "Für den USB-Weg: ein leerer FAT32-USB-Stick. Kein SSH nötig, aber dieser Weg ist neu und in wenigen Autos erprobt.",
      ],
      [
        "Kablo yolu için: ENET kablosu, açık SSH ve ünitenin root parolası. Fabrika çıkışı NBT'de SSH kapalıdır.",
        "For the cable way: an ENET cable, open SSH and the head unit's root password. SSH is closed on a stock NBT.",
        "Für den Kabelweg: ein ENET-Kabel, offenes SSH und das Root-Passwort der Headunit. Auf einem serienmäßigen NBT ist SSH zu.",
      ],
      NEED_DATA_CABLE,
    ],
    parts: [
      {
        title: ["1. yol: USB bellek (SSH gerekmez)", "Way 1: USB stick (no SSH needed)", "Weg 1: USB-Stick (kein SSH nötig)"],
        steps: [
          [
            "Evde NBT sayfasını açıp valinet/nbt-aacp kartını, sonra \"{transportUsb}\" seçeneğini seçin.",
            "At home, open the NBT page and choose the valinet/nbt-aacp card, then \"{transportUsb}\".",
            "Öffne zu Hause die NBT-Seite und wähle die Karte valinet/nbt-aacp, dann \"{transportUsb}\".",
          ],
          [
            "Bir sürüm ve USB belleğinizi seçin, onay kutusunu işaretleyip \"{prepareNbtUsbBtn}\" düğmesine basın. Bitince \"{usbEjectBtn}\"ı seçin.",
            "Choose a release and your USB stick, tick the confirmation box and press \"{prepareNbtUsbBtn}\". When it is done, select \"{usbEjectBtn}\".",
            "Wähle eine Version und deinen USB-Stick, setz das Bestätigungshäkchen und drück \"{prepareNbtUsbBtn}\". Wenn es fertig ist, wähle \"{usbEjectBtn}\".",
          ],
          PARK,
          [
            "Belleği araca takın, MENU > Ayarlar > Yazılım güncelleme'yi açın. iDrive \"işlem şu anda yapılamıyor\" gibi bir hata gösterir. Bu beklenen bir durumdur, dosyalar o sırada kopyalanmıştır.",
            "Plug the stick into the car and open MENU > Settings > Software update. iDrive shows an error such as \"Operation currently not available\". That is expected; the files are already copied by then.",
            "Steck den Stick ins Auto und öffne MENU > Einstellungen > Software-Update. iDrive zeigt einen Fehler wie \"Vorgang derzeit nicht möglich\". Das ist erwartet; die Dateien sind dann schon kopiert.",
          ],
          [
            "Belleği çıkarın, arabayı kilitleyip anahtarı uzaklaştırın. 10 ile 30 dakika bekleyip kontağı yeniden açın.",
            "Take the stick out, lock the car and keep the key away. Wait 10 to 30 minutes, then switch the ignition on again.",
            "Nimm den Stick heraus, schließ das Auto ab und halte den Schlüssel fern. Warte 10 bis 30 Minuten, dann schalte die Zündung wieder ein.",
          ],
        ],
      },
      {
        title: ["2. yol: ENET kablosu", "Way 2: ENET cable", "Weg 2: ENET-Kabel"],
        steps: [
          [
            "SSH kapalıysa önce onu açtırın. HU Tool ile hazırlanmış NBT_SSH.BIN dosyanız varsa \"{navSshOpen}\" sayfası onu USB belleğe yazar. Dikkat: bu dosya ünitenin güvenlik duvarını kapalı, SSH'yi açık tutar. 1. yol (USB bellek) için SSH gerekmez. SSH açılınca aynı sayfadaki \"{permanentBtn}\" düğmesi, SSH'nin araba uyuduktan sonra 22 numaralı porttan yanıt vermesini sağlayan ayarı kaydeder.",
            "If SSH is closed, get it opened first. If you have an NBT_SSH.BIN file made with HU Tool, the \"{navSshOpen}\" page writes it to a USB stick. Be aware: this file keeps the head unit's firewall off and SSH open. Way 1 (USB stick) needs no SSH. When SSH is open, \"{permanentBtn}\" on the same page stores the setting with which SSH answers on port 22 after the car has slept.",
            "Ist SSH zu, lass es zuerst öffnen. Hast du eine mit HU Tool erzeugte NBT_SSH.BIN-Datei, schreibt die Seite \"{navSshOpen}\" sie auf einen USB-Stick. Beachte: diese Datei hält die Firewall der Headunit aus und SSH offen. Weg 1 (USB-Stick) braucht kein SSH. Ist SSH offen, speichert \"{permanentBtn}\" auf derselben Seite die Einstellung, mit der SSH nach dem Schlafen des Autos auf Port 22 antwortet.",
          ],
          [
            "Evde NBT sayfasında bir paket seçin. Bir sürümün yanındaki \"{preDownloadBtn}\" düğmesine basın.",
            "At home, choose a package on the NBT page. Press \"{preDownloadBtn}\" next to a release.",
            "Wähle zu Hause ein Paket auf der NBT-Seite. Drück \"{preDownloadBtn}\" neben einer Version.",
          ],
          [
            "Arabada JayJay3071 paketinin 2026.11.28 veya daha eski sürümü varsa önce kaldırıp üniteyi yeniden başlatın.",
            "If the car has version 2026.11.28 or older of the JayJay3071 package, remove it and restart the head unit first.",
            "Hat das Auto Version 2026.11.28 oder älter des JayJay3071-Pakets, entferne es zuerst und starte die Headunit neu.",
          ],
          PARK,
          PLUG_ENET,
          [
            "\"{discoverBtn}\" düğmesine, sonra bulunan ünitenin yanındaki \"{useCandidate}\" düğmesine basın ve root parolasını girin. SSH'yi HU Tool dosyasıyla açtıysanız portu 31 yapın.",
            "Press \"{discoverBtn}\", then \"{useCandidate}\" next to the unit it finds, and enter the root password. If you opened SSH with a HU Tool file, set the port to 31.",
            "Drück \"{discoverBtn}\", dann \"{useCandidate}\" neben der gefundenen Headunit, und gib das Root-Passwort ein. Hast du SSH mit einer HU-Tool-Datei geöffnet, stell den Port auf 31.",
          ],
          CHECK,
          INSTALL,
          ["\"{rebootBtn}\" düğmesine basın.", "Press \"{rebootBtn}\".", "Drück \"{rebootBtn}\"."],
        ],
      },
      {
        title: ["Kurulumdan sonra", "After installing", "Nach der Installation"],
        steps: [
          [
            "İlk açılışta 2 dakika kontağı kapatmayın. Ekranın altındaki kutu yeşile dönene kadar bekleyin, yoksa yeniden kurmanız gerekir.",
            "Leave the ignition on for 2 minutes after the first start. Wait until the box at the bottom of the screen turns green, or you will have to install again.",
            "Lass die Zündung nach dem ersten Start 2 Minuten an. Warte, bis das Feld unten auf dem Bildschirm grün wird, sonst musst du erneut installieren.",
          ],
          [
            "Telefonu arabanın USB girişine takın ve BACK düğmesini basılı tutun. CarPlay / Android Auto ekranı açılır.",
            "Plug the phone into the car's USB port and hold the BACK button. The CarPlay / Android Auto screen opens.",
            "Steck das Telefon in den USB-Anschluss des Autos und halte die BACK-Taste gedrückt. Der CarPlay- / Android-Auto-Bildschirm öffnet sich.",
          ],
          [
            "valinet paketinde telefonu bir kez seçin: OPTION > Settings > Connections.",
            "With the valinet package, tick your phone once: OPTION > Settings > Connections.",
            "Beim valinet-Paket hak dein Telefon einmal an: OPTION > Settings > Connections.",
          ],
          [
            "İlk bağlantı 3 dakika sürebilir. iPhone sorarsa \"Güven\"e dokunup şifrenizi girin.",
            "The first connection can take 3 minutes. If the iPhone asks, tap \"Trust\" and enter your code.",
            "Die erste Verbindung kann 3 Minuten dauern. Fragt das iPhone, tippe auf \"Vertrauen\" und gib deinen Code ein.",
          ],
        ],
      },
      {
        title: ["Paketi kaldırma", "Removing the package", "Paket entfernen"],
        steps: [
          [
            "Kablo ve SSH varsa NBT sayfasında kurulu paketi seçin, \"{transportSsh}\" seçeneği görünüyorsa onu seçin ve 2. yoldaki gibi bağlanın. \"{probeBtn}\" düğmesine basın, onay kutusunu işaretleyin, \"{uninstallBtn}\" düğmesine basın, sonra üniteyi yeniden başlatın.",
            "With the cable and SSH, on the NBT page choose the installed package, select \"{transportSsh}\" if that choice is shown, and connect as in Way 2. Press \"{probeBtn}\", tick the confirmation box, press \"{uninstallBtn}\", then restart the head unit.",
            "Mit Kabel und SSH wähle auf der NBT-Seite das installierte Paket, wähle \"{transportSsh}\", falls diese Wahl gezeigt wird, und verbinde dich wie in Weg 2. Drück \"{probeBtn}\", setz das Bestätigungshäkchen, drück \"{uninstallBtn}\", dann starte die Headunit neu.",
          ],
          [
            "valinet paketini SSH olmadan arabadan da kaldırabilirsiniz: Ayarlar > Sistem > Uninstall. Sonra üniteyi yeniden başlatın.",
            "You can also remove the valinet package in the car, without SSH: Settings > System > Uninstall. Then restart the head unit.",
            "Du kannst das valinet-Paket auch im Auto ohne SSH entfernen: Settings > System > Uninstall. Starte danach die Headunit neu.",
          ],
        ],
      },
    ],
    problems: [
      {
        problem: ["Müzik sesi gelmiyor", "No music", "Keine Musik"],
        answer: [
          "CarPlay / Android Auto ekranı açılana kadar BACK düğmesini basılı tutun, sonra OPTION > Settings > Sound > Playback method ayarını F3'ten Legacy (F6) seçeneğine alıp üniteyi yeniden başlatın. Bu bazı araç sahiplerinde işe yaradı. Bazı eski yazılımlarda yaramıyor, 2012 yazılımlı NBT'lerde müzik henüz çalışmıyor.",
          "Hold BACK until the CarPlay / Android Auto screen opens, then change OPTION > Settings > Sound > Playback method from F3 to Legacy (F6) and restart the head unit. This helped some owners. It does not help on some older software, and on an NBT with 2012 software music does not work yet.",
          "Halte BACK gedrückt, bis sich der CarPlay- / Android-Auto-Bildschirm öffnet, stell dann OPTION > Settings > Sound > Playback method von F3 auf Legacy (F6) und starte die Headunit neu. Das hat manchen Besitzern geholfen. Bei mancher älteren Software hilft es nicht, und auf einem NBT mit Software von 2012 läuft Musik noch nicht.",
        ],
      },
      {
        problem: ["NBT_SSH.BIN'den sonra ConnectedDrive çalışmıyor", "ConnectedDrive stopped after NBT_SSH.BIN", "ConnectedDrive geht nach NBT_SSH.BIN nicht mehr"],
        answer: [
          "HU Tool dosyası güvenlik duvarını kapatır ve ConnectedDrive'ı bozar. Önce \"{navSshOpen}\" sayfasında SSH'yi kalıcı yapın. Sonra NBT sayfasında 22 numaralı portla bağlanıp \"{checkBtn}\" düğmesine basın: uygulama sorunu bulursa altında düzeltmeyi sunar. Geri alınabilir.",
          "The HU Tool file switches the firewall off and breaks ConnectedDrive. First make SSH permanent on the \"{navSshOpen}\" page. Then connect on the NBT page over port 22 and press \"{checkBtn}\": if the app finds this problem, it offers the fix below. The fix can be undone.",
          "Die HU-Tool-Datei schaltet die Firewall aus und stört ConnectedDrive. Mach zuerst SSH auf der Seite \"{navSshOpen}\" dauerhaft. Verbinde dich dann auf der NBT-Seite über Port 22 und drück \"{checkBtn}\": findet die App dieses Problem, bietet sie darunter die Korrektur an. Die Korrektur lässt sich rückgängig machen.",
        ],
      },
      {
        problem: ["Menüde yok, BACK düğmesi bir şey açmıyor", "Nothing in the menu, and BACK opens nothing", "Nichts im Menü, und BACK öffnet nichts"],
        answer: [
          "REMOTE_HMI kodlamasını kontrol ettirin, üniteyi yeniden başlatın, olmazsa yeniden kurun. TERMINAL_UI'yi zorla açtırmayın.",
          "Have the REMOTE_HMI coding checked, restart the head unit, and install again if that does not help. Do not have TERMINAL_UI forced on.",
          "Lass die REMOTE_HMI-Codierung prüfen, starte die Headunit neu und installiere erneut, wenn das nicht hilft. Lass TERMINAL_UI nicht erzwingen.",
        ],
      },
      {
        problem: ["Güncellemeden sonra telefon bağlanmıyor", "The phone does not connect after an update", "Das Telefon verbindet sich nach einem Update nicht"],
        answer: [
          "Yeni valinet sürümleri yalnızca seçtiğiniz telefonları kullanır. Telefonu takın, CarPlay / Android Auto ekranı açılana kadar BACK düğmesini basılı tutun, sonra OPTION > Settings > Connections altında Wired veya Wireless bölümünde telefonu bir kez işaretleyin.",
          "Newer valinet releases only use phones you have ticked. Plug the phone in, hold BACK until the CarPlay / Android Auto screen opens, then tick it once under OPTION > Settings > Connections, in Wired or Wireless.",
          "Neuere valinet-Versionen nutzen nur Telefone, die du angehakt hast. Steck das Telefon an, halte BACK gedrückt, bis sich der CarPlay- / Android-Auto-Bildschirm öffnet, und hak es dann einmal unter OPTION > Settings > Connections an, bei Wired oder Wireless.",
        ],
      },
      {
        problem: ["CarPlay sürekli kopuyor", "CarPlay keeps dropping", "CarPlay bricht immer wieder ab"],
        answer: [
          "Çoğu zaman kablodandır. iPhone'u güncelleyin. Orijinal veya başka bir veri kablosu deneyin: olabildiğince kısa, araya hub veya uzatma koymadan. Sürerse OPTION > Settings > Connections > Wired altında \"Limit supplied power for connected device\" seçeneğini işaretleyip telefonu yeniden takın. Bunlar araç sahiplerinin işine yarayanlardır.",
          "It is mostly the cable. Update the iPhone. Try the original or another data cable: as short as possible, with no hub or extension. If it goes on, tick \"Limit supplied power for connected device\" under OPTION > Settings > Connections > Wired and plug the phone in again. These are the things that helped owners.",
          "Meist liegt es am Kabel. Aktualisiere das iPhone. Probier das Original- oder ein anderes Datenkabel: so kurz wie möglich, ohne Hub oder Verlängerung. Geht es weiter, hak \"Limit supplied power for connected device\" unter OPTION > Settings > Connections > Wired an und steck das Telefon erneut an. Das sind die Dinge, die Besitzern geholfen haben.",
        ],
      },
      {
        problem: ["Yan veya üst görüş kamerası üniteyi yeniden başlatıyor", "The side view or top view camera restarts the head unit", "Die Seiten- oder Top-View-Kamera startet die Headunit neu"],
        answer: [
          "Araç sahipleri bunu eski paket sürümlerinde bildirdi. Paketi güncelleyin ve kamerayı önce park halindeyken deneyin. Sorun sürerse CarPlay kuruluyken yan görüş düğmesini kullanmayın veya paketi kaldırın.",
          "Owners reported this with older package releases. Update the package and try the camera while parked first. If it still happens, do not use the side view button while CarPlay is installed, or remove the package.",
          "Besitzer haben das bei älteren Paketversionen gemeldet. Aktualisiere das Paket und probier die Kamera zuerst im Stand. Passiert es weiter, nutze die Seitenansicht-Taste nicht, solange CarPlay installiert ist, oder entferne das Paket.",
        ],
      },
      {
        problem: ["Kablosuz için hangi USB Wi-Fi adaptörü?", "Which USB Wi-Fi stick works for wireless?", "Welcher USB-Wi-Fi-Stick geht für kabellos?"],
        answer: [
          "valinet'in belgelerinde şunlar var: TP-Link Archer T3U, T3U Nano, T2U Nano, T2U v3, T2U Plus ve Mercusys MA30N. Archer T2U ve T3U Plus listede yok, adları benzese de içleri farklı.",
          "valinet's documentation lists these: TP-Link Archer T3U, T3U Nano, T2U Nano, T2U v3, T2U Plus and Mercusys MA30N. The Archer T2U and T3U Plus are not on the list: the names are similar, but the chip is another one.",
          "In der Dokumentation von valinet stehen: TP-Link Archer T3U, T3U Nano, T2U Nano, T2U v3, T2U Plus und Mercusys MA30N. Archer T2U und T3U Plus stehen nicht auf der Liste: die Namen ähneln sich, der Chip ist aber ein anderer.",
        ],
      },
      {
        problem: ["NBT_SSH.BIN belleği SSH'yi açmadı", "The NBT_SSH.BIN stick did not open SSH", "Der NBT_SSH.BIN-Stick hat SSH nicht geöffnet"],
        answer: [
          "Bellek takılı ve kontak açıkken 10 dakika bekleyin. Sonra belleği çıkarmadan üniteyi yeniden başlatın, 2 dakika sonra 31 numaralı portu deneyin. Bir araç sahibinde 30 dakika beklemek gerekmiş. Araç sahiplerine göre bazı NBT yazılımları bu belleği kabul etmiyor.",
          "Leave the stick in for 10 minutes with the ignition on. Then restart the head unit with the stick still in, and try port 31 after 2 minutes. One owner had to wait 30 minutes. Owners report that some NBT software does not take this stick.",
          "Lass den Stick 10 Minuten bei eingeschalteter Zündung stecken. Starte dann die Headunit neu, während der Stick noch steckt, und probier nach 2 Minuten Port 31. Ein Besitzer musste 30 Minuten warten. Besitzer berichten, dass manche NBT-Software diesen Stick nicht annimmt.",
        ],
      },
      {
        problem: ["Güç düğmesi üniteyi yeniden başlatmıyor", "The power button does not restart the head unit", "Die Power-Taste startet die Headunit nicht neu"],
        answer: [
          "Bazı araçlarda bu düğme işe yaramıyor. Arabayı kilitleyin, anahtarı 10 ile 30 dakika uzakta tutun, sonra kontağı açın.",
          "In some cars this button does nothing. Lock the car, keep the key away for 10 to 30 minutes, then switch the ignition on.",
          "In manchen Autos macht diese Taste nichts. Schließ das Auto ab, halte den Schlüssel 10 bis 30 Minuten fern, dann schalte die Zündung ein.",
        ],
      },
      {
        problem: ["iDrive düzgün açılmıyor", "iDrive does not start properly", "iDrive startet nicht richtig"],
        answer: [
          "Telefonu çıkarın. NBT sayfasının sonundaki \"{offStickOpenBtn}\" ile acil durum USB belleği hazırlayın (içinde disable_aacp.txt adında boş bir dosya olan FAT32 bellek). Belleği araca takıp üniteyi yeniden başlatın. Bellek takılıyken paket çalışmaz. Bu sırada kodlama veya yazılım yüklemesi yapmayın.",
          "Unplug the phone. Make an emergency USB stick with \"{offStickOpenBtn}\" at the end of the NBT page (a FAT32 stick with an empty file named disable_aacp.txt). Plug it into the car and restart the head unit. The package stays off while the stick is in. Do not code or flash the car meanwhile.",
          "Zieh das Telefon ab. Erstelle mit \"{offStickOpenBtn}\" am Ende der NBT-Seite einen Notfall-USB-Stick (ein FAT32-Stick mit einer leeren Datei namens disable_aacp.txt). Steck ihn ins Auto und starte die Headunit neu. Das Paket bleibt aus, solange der Stick steckt. Codier oder flash das Auto in der Zeit nicht.",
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
      "Sichere zuerst deine FSC-Codes. Bei manchen NBT-EVO-Headunits sind nach einer Installation die Freischaltcodes für CarPlay und Navigation verschwunden. Diese App sichert sie nicht. Nimm E-Sys, Expert Mode > FSC-Extended, und bewahre die Sicherung sicher auf. Diese Codes gehören zu deinem Auto: teile sie nie. Nutze in E-Sys nicht StoreFSC oder StoreFSCCert: die schreiben auf die Headunit. Die Schritte stehen hinter dem Link \"FSC backup\" in der Anleitung.",
    ],
    need: [
      NEED_ENET,
      [
        "FSC kodlarının ve kodlamanın yedeği.",
        "A backup of your FSC codes and coding.",
        "Eine Sicherung deiner FSC-Codes und der Codierung.",
      ],
      [
        "Çalışan BMW CarPlay'i. CarPlay Advanced Settings arabaya CarPlay eklemez, var olan CarPlay'e ayarlar ekler. Android Auto paketi de CarPlay'in Wi-Fi ağını kullanır.",
        "BMW's own CarPlay, already working. CarPlay Advanced Settings does not add CarPlay to a car; it adds settings to the CarPlay you have. The Android Auto package uses CarPlay's Wi-Fi network too.",
        "BMWs eigenes CarPlay, das schon läuft. CarPlay Advanced Settings fügt einem Auto kein CarPlay hinzu; es ergänzt Einstellungen zum vorhandenen CarPlay. Das Android-Auto-Paket nutzt auch das Wi-Fi-Netz von CarPlay.",
      ],
      [
        "Menünün görünmesi için A4A (uygulamalar) kodlaması açık olmalı.",
        "The A4A (apps) coding must be active for the menu to appear.",
        "Die A4A-Codierung (Apps) muss aktiv sein, damit das Menü erscheint.",
      ],
      [
        "Arabada kullanmak için telefonunuzdan internet paylaşımı. SSH açma aracı her açılışta internet ister.",
        "A phone hotspot for the car. The tool that opens SSH needs the internet every time you start it.",
        "Ein Handy-Hotspot fürs Auto. Das Werkzeug, das SSH öffnet, braucht bei jedem Start Internet.",
      ],
    ],
    parts: [
      {
        title: HOME,
        steps: [
          [
            "NBT EVO sayfasını açıp Apple CarPlay veya Android Auto'yu seçin.",
            "Open the NBT EVO page and choose Apple CarPlay or Android Auto.",
            "Öffne die NBT-EVO-Seite und wähle Apple CarPlay oder Android Auto.",
          ],
          [
            "CarPlay Advanced Settings için programın önceden seçtiği sürümü bırakın. iDrive 6'da ve projenin listesinde olmayan iDrive 5 ünitelerinde, 2.0.0-rc.1'den eski sürümlerde açılış koruması yoktur: ünite sürekli yeniden başlarsa paket kendini kapatamaz. Program bu ünitelere böyle bir sürüm kurmaz.",
            "For CarPlay Advanced Settings, keep the release the app has selected. On iDrive 6, and on iDrive 5 units that are not on the project's list, releases older than 2.0.0-rc.1 have no startup protection: if the head unit keeps restarting, the package cannot switch itself off. The app does not install such a release on these units.",
            "Für CarPlay Advanced Settings lass die Version, die die App gewählt hat. Auf iDrive 6 und auf iDrive-5-Headunits, die nicht auf der Liste des Projekts stehen, haben Versionen älter als 2.0.0-rc.1 keinen Startschutz: startet die Headunit immer wieder neu, kann das Paket sich nicht selbst abschalten. Die App installiert so eine Version auf diesen Headunits nicht.",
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
            "Verbinde den Computer mit dem Hotspot deines Telefons. Drück auf der Seite \"{navSshOpen}\" \"{launchBavarianBtn}\".",
          ],
          [
            "Açılan pencerede Car IP kutusunu boş bırakıp Enable SSH'ye basın. SSH, ünite yeniden başlayana kadar açık kalır.",
            "In the window that opens, leave Car IP empty and click Enable SSH. SSH stays open until the head unit restarts.",
            "Lass im sich öffnenden Fenster Car IP leer und klick Enable SSH. SSH bleibt offen, bis die Headunit neu startet.",
          ],
          [
            "NBT EVO sayfasına dönün. \"{discoverBtn}\" düğmesine, sonra bulunan ünitenin yanındaki \"{useCandidate}\" düğmesine basın. Parolayı önce boş bırakın. Giriş reddedilirse paketin aşağıdaki sayfasına bakın.",
            "Go back to the NBT EVO page. Press \"{discoverBtn}\", then \"{useCandidate}\" next to the unit it finds. Leave the password empty at first. If the login is refused, see the package's page linked below.",
            "Geh zurück zur NBT-EVO-Seite. Drück \"{discoverBtn}\", dann \"{useCandidate}\" neben der gefundenen Headunit. Lass das Passwort zuerst leer. Wird die Anmeldung abgelehnt, sieh auf der unten verlinkten Seite des Pakets nach.",
          ],
          CHECK,
          INSTALL,
          [
            "\"{rebootBtn}\" düğmesine bir kez basın. Üniteyi art arda yeniden başlatmayın.",
            "Press \"{rebootBtn}\" once. Do not restart the head unit again and again.",
            "Drück \"{rebootBtn}\" einmal. Starte die Headunit nicht immer wieder neu.",
          ],
        ],
      },
      {
        title: ["Kurulumdan sonra", "After installing", "Nach der Installation"],
        steps: [
          [
            "CarPlay: Medya/Radyo > CarPlay Advanced Settings'i açın. İlk kurulumda bütün seçenekler kapalıdır, istediğinizi açın.",
            "CarPlay: open Media/Radio > CarPlay Advanced Settings. All options are off at first; turn on the ones you want.",
            "CarPlay: öffne Medien/Radio > CarPlay Advanced Settings. Zuerst sind alle Optionen aus; schalte die ein, die du willst.",
          ],
          [
            "Android Auto: Medya/Radyo > Android Auto'yu başlatın. Telefonu arabadan silip Bluetooth ile yeniden eşleştirmeniz gerekebilir.",
            "Android Auto: start Media/Radio > Android Auto. You may have to remove the phone from the car and pair it again over Bluetooth.",
            "Android Auto: starte Medien/Radio > Android Auto. Du musst das Telefon vielleicht aus dem Auto löschen und erneut per Bluetooth koppeln.",
          ],
          [
            "Android Auto için Mobil cihazlar bölümünde telefonun \"Ses\" seçeneği açık, \"Uygulamalar\" seçeneği kapalı olsun.",
            "For Android Auto, tick \"Audio\" for the phone under Mobile devices and leave \"Apps\" unticked.",
            "Für Android Auto hak unter Mobile Geräte beim Telefon \"Audio\" an und lass \"Apps\" ohne Häkchen.",
          ],
        ],
      },
      {
        title: ["Paketi kaldırma", "Removing the package", "Paket entfernen"],
        steps: [
          [
            "SSH'yi yeniden açıp kurulumdaki gibi bağlanın. NBT EVO sayfasında paketi, sonra kurulu sürümü veya daha yenisini seçin. Eski bir sürümle kaldırmak dosya bırakabilir.",
            "Open SSH again and connect as for the installation. On the NBT EVO page choose the package, then the installed release or a newer one. Removing with an older release can leave files behind.",
            "Öffne SSH erneut und verbinde dich wie bei der Installation. Wähle auf der NBT-EVO-Seite das Paket, dann die installierte Version oder eine neuere. Entfernen mit einer älteren Version kann Dateien zurücklassen.",
          ],
          [
            "\"{probeBtn}\" düğmesine basın, onay kutusunu işaretleyin, \"{uninstallBtn}\", sonra \"{rebootBtn}\" düğmesine basın.",
            "Press \"{probeBtn}\", tick the confirmation box, press \"{uninstallBtn}\", then \"{rebootBtn}\".",
            "Drück \"{probeBtn}\", setz das Bestätigungshäkchen, drück \"{uninstallBtn}\", dann \"{rebootBtn}\".",
          ],
        ],
      },
    ],
    problems: [
      {
        problem: ["Ünite sürekli yeniden başlıyor", "The head unit keeps restarting", "Die Headunit startet immer wieder neu"],
        answer: [
          "Yeniden başlatmayı denemeyi bırakın ve projenin sayfasında yardım isteyin. Art arda çökme kodların silinmesine yol açabilir.",
          "Stop restarting it and ask for help on the project's page. Repeated crashes may lead to lost activation codes.",
          "Hör auf, sie neu zu starten, und frag auf der Seite des Projekts um Hilfe. Wiederholte Abstürze können Freischaltcodes löschen.",
        ],
      },
      {
        problem: [
          "CarPlay veya navigasyon artık etkin değil",
          "CarPlay or navigation is no longer activated",
          "CarPlay oder Navigation ist nicht mehr freigeschaltet",
        ],
        answer: [
          "FSC kodları silinmiş olabilir. Üniteyi yeniden başlatıp durmayın. Aşağıdaki \"FSC yedeği\" bağlantısındaki adımları izleyin.",
          "The FSC codes may be gone. Do not keep restarting the head unit. Follow the steps behind the \"FSC\" link below.",
          "Die FSC-Codes können weg sein. Starte die Headunit nicht immer wieder neu. Folge den Schritten hinter dem \"FSC\"-Link unten.",
        ],
      },
      {
        problem: ["Yeniden başlattıktan sonra bağlanılamıyor", "No connection after a restart", "Keine Verbindung nach einem Neustart"],
        answer: [
          "Geçici SSH kapanmıştır. \"{navSshOpen}\" sayfasından yeniden açın.",
          "The temporary SSH access has closed. Open it again on the \"{navSshOpen}\" page.",
          "Der vorübergehende SSH-Zugang ist zu. Öffne ihn erneut auf der Seite \"{navSshOpen}\".",
        ],
      },
      {
        problem: ["Android Auto \"Connecting\" yazısında kalıyor", "Android Auto stays on \"Connecting\"", "Android Auto bleibt bei \"Connecting\" stehen"],
        answer: [
          "iDrive'da telefonun \"Ses\" seçeneğini açın, olmazsa telefonu yeniden eşleştirin. AAIDrive kuruluysa kaldırın.",
          "Tick \"Audio\" for the phone in iDrive, and pair the phone again if that does not help. Remove AAIDrive if it is installed.",
          "Hak in iDrive beim Telefon \"Audio\" an, und kopple das Telefon erneut, wenn das nicht hilft. Entferne AAIDrive, falls es installiert ist.",
        ],
      },
      PROBLEM_CONNECTION_LOST,
      PROBLEM_IDRIVEDECK,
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
      "Dieses Paket ist neu und wurde in wenigen Autos erprobt. Startet CarPlay oder Android Auto, während der Rückwärtsgang eingelegt ist, kann das Bild des Telefons die Rückfahrkamera verdecken. Verlass dich nicht auf die Kamera und probier es zuerst im Stand.",
    ],
    need: [
      NEED_ENET,
      [
        "iDrive 4 yazılımlı bir NBT EVO. Yazılımı \"NBTevo_E16202A\" gibi bir ad taşır. Program bağlanınca kendisi denetler.",
        "An NBT EVO with iDrive 4 software, with a name such as \"NBTevo_E16202A\". The app checks this itself when it connects.",
        "Ein NBT EVO mit iDrive-4-Software, mit einem Namen wie \"NBTevo_E16202A\". Die App prüft das selbst, wenn sie sich verbindet.",
      ],
      [
        "Ünitede açık SSH ve root parolası. Paket SSH'yi açmaz. SSH kapalıysa \"{navSshOpen}\" sayfasındaki \"{launchBavarianBtn}\" (Seçenek A, geçici) SSH'yi yeniden başlatmaya kadar açar. Geliştiricisi kalıcı bir şey yazmadığını söylüyor, ama iDrive 4'te çalıştığı doğrulanmadı. Kalıcı araç (Seçenek B) iDrive 4'te kullanılamaz.",
        "SSH open on the head unit, and its root password. The package does not open SSH. If it is closed, the \"{launchBavarianBtn}\" option (A, temporary) on the \"{navSshOpen}\" page opens it until the next restart. Its developer says that nothing is stored on the unit, but nobody has confirmed that it works on iDrive 4. The permanent tool (option B) cannot be used on iDrive 4.",
        "SSH offen auf der Headunit und ihr Root-Passwort. Das Paket öffnet SSH nicht. Ist es zu, öffnet die Option \"{launchBavarianBtn}\" (A, vorübergehend) auf der Seite \"{navSshOpen}\" es bis zum nächsten Neustart. Der Entwickler sagt, dass nichts auf der Headunit gespeichert wird, aber niemand hat bestätigt, dass es auf iDrive 4 geht. Das dauerhafte Werkzeug (Option B) geht auf iDrive 4 nicht.",
      ],
      [
        "Apple CarPlay için ünitede Apple çipi olmalı. Program görmezse söyler. Android Auto çipsiz çalışır.",
        "For Apple CarPlay the head unit needs its Apple chip. The app tells you if it does not see one. Android Auto works without it.",
        "Für Apple CarPlay braucht die Headunit ihren Apple-Chip. Die App sagt dir, wenn sie keinen sieht. Android Auto läuft ohne ihn.",
      ],
    ],
    parts: [
      {
        title: HOME,
        steps: [
          [
            "\"{navNbtevoId4}\" sayfasını açın. Paket hem CarPlay'i hem Android Auto'yu kurar. En yeni sürümü bırakın, 1.7.1'den eskiler kurulmaz.",
            "Open the \"{navNbtevoId4}\" page. The package installs both CarPlay and Android Auto. Keep the newest release; those before 1.7.1 are not installed.",
            "Öffne die Seite \"{navNbtevoId4}\". Das Paket installiert CarPlay und Android Auto. Lass die neueste Version; die vor 1.7.1 werden nicht installiert.",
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
            "Drück \"{discoverBtn}\", dann \"{useCandidate}\" neben der gefundenen Headunit, und tippe das Root-Passwort.",
          ],
          CHECK,
          [
            "Program yazılımınızın projenin listesinde olmadığını söylerse paket orada çalışmayabilir. Yalnızca bunu kabul ediyorsanız kurun.",
            "If the app says that the project has not listed your software yet, the package may not work on it. Install only if you accept that.",
            "Sagt die App, dass das Projekt deine Software noch nicht gelistet hat, funktioniert das Paket darauf möglicherweise nicht. Installiere nur, wenn du das akzeptierst.",
          ],
          INSTALL,
          [
            "\"{rebootBtn}\" düğmesine bir kez basın. Ekran yaklaşık bir dakika kararır.",
            "Press \"{rebootBtn}\" once. The screen goes dark for about a minute.",
            "Drück \"{rebootBtn}\" einmal. Der Bildschirm wird etwa eine Minute dunkel.",
          ],
        ],
      },
      {
        title: ["Kurulumdan sonra", "After installing", "Nach der Installation"],
        steps: [
          [
            "Telefonu arabayla Bluetooth üzerinden eşleştirin. Android Auto bunu kabloyla da ister.",
            "Pair the phone with the car over Bluetooth. Android Auto needs this with a cable too.",
            "Kopple das Telefon per Bluetooth mit dem Auto. Android Auto braucht das auch mit Kabel.",
          ],
          [
            "Multimedya menüsünde Android Auto veya Apple CarPlay'i seçin, sonra Open satırına basın.",
            "In the Multimedia menu choose Android Auto or Apple CarPlay, then Open.",
            "Wähle im Multimedia-Menü Android Auto oder Apple CarPlay, dann Open.",
          ],
          [
            "Kablosuz için telefonda Wi-Fi'ı açın. Kablo için menüde Connection satırını Wired (USB) yapın, Restart'a basın ve telefonu takın.",
            "Without a cable, turn on Wi-Fi on the phone. With a cable, set Connection to Wired (USB) in the menu, press Restart, then plug the phone in.",
            "Ohne Kabel schalte Wi-Fi am Telefon ein. Mit Kabel stell im Menü Connection auf Wired (USB), drück Restart und steck dann das Telefon an.",
          ],
        ],
      },
      {
        title: ["Güncelleme ve kaldırma", "Updating and removing", "Aktualisieren und entfernen"],
        steps: [
          [
            "Güncellemek için yeni sürümü seçip \"{installBtn}\" düğmesine basın. Arabadaki ayarlarınız kalır.",
            "To update, choose the new release and press \"{installBtn}\". Your settings in the car are kept.",
            "Zum Aktualisieren wähle die neue Version und drück \"{installBtn}\". Deine Einstellungen im Auto bleiben erhalten.",
          ],
          [
            "Kaldırmak için bağlanın, \"{probeBtn}\", sonra \"{uninstallBtn}\" düğmesine basın. Arabanın kendi Wi-Fi ayarları önce geri konur, paketin ayarları silinir. Menüler yeniden başlatınca kaybolur.",
            "To remove it, connect, press \"{probeBtn}\", then \"{uninstallBtn}\". The car's own Wi-Fi settings are put back first, and the settings of the package are deleted. The menu entries go with the next restart.",
            "Zum Entfernen verbinde dich, drück \"{probeBtn}\", dann \"{uninstallBtn}\". Zuerst werden die eigenen Wi-Fi-Einstellungen des Autos wiederhergestellt, und die Einstellungen des Pakets werden gelöscht. Die Menüeinträge verschwinden mit dem nächsten Neustart.",
          ],
        ],
      },
    ],
    problems: [
      {
        problem: ["Program diskin dolu olduğunu söylüyor", "The app says that the disk is full", "Die App sagt, die Festplatte ist voll"],
        answer: [
          "Navigasyonun kaydettiği yolculuklar diski doldurmuş olabilir. Orada bir şey silmeden önce projenin sayfasında sorun.",
          "Trips that the navigation has recorded may fill it. Ask on the project's page before you delete anything there.",
          "Fahrten, die die Navigation aufgezeichnet hat, können sie füllen. Frag auf der Seite des Projekts, bevor du dort etwas löschst.",
        ],
      },
      {
        problem: ["Telefon bağlanmıyor", "The phone does not connect", "Das Telefon verbindet sich nicht"],
        answer: [
          "Paketin menüsünde Restart'a basın. Olmazsa telefonu arabadan, arabayı telefondan silip yeniden eşleştirin.",
          "Press Restart in the menu of the package. If that does not help, delete the phone in the car and the car on the phone, and pair them again.",
          "Drück Restart im Menü des Pakets. Hilft das nicht, lösch das Telefon im Auto und das Auto auf dem Telefon und kopple sie erneut.",
        ],
      },
      {
        problem: ["Yeniden başlattıktan sonra bağlanılamıyor", "No connection after a restart", "Keine Verbindung nach einem Neustart"],
        answer: [
          "SSH bazı ünitelerde yeniden başlatınca kapanır. Program ancak SSH yeniden açılınca bağlanır.",
          "On some units SSH closes with a restart. The app can connect again only when SSH is open.",
          "Auf manchen Headunits geht SSH mit einem Neustart zu. Die App kann sich erst wieder verbinden, wenn SSH offen ist.",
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
      "CIC-HIGH-Pakete lassen sich ohne deine eigenen Zertifikat- und Schlüsseldateien nicht installieren. Die App liefert sie nicht und nutzt auch nicht die aus einem Paket. Hast du sie nicht, lies vor dem Start die Seiten der Projekte.",
    ],
    need: [
      ["İçi boş, FAT32 bir USB bellek.", "An empty FAT32 USB stick.", "Ein leerer FAT32-USB-Stick."],
      [
        "Sertifika ve anahtar: CarPlay için certificate.p7b ve identity.pk8, Android Auto için AAHU.CRT ve AAHU.KEY.",
        "Certificate and key: certificate.p7b and identity.pk8 for CarPlay, AAHU.CRT and AAHU.KEY for Android Auto.",
        "Zertifikat und Schlüssel: certificate.p7b und identity.pk8 für CarPlay, AAHU.CRT und AAHU.KEY für Android Auto.",
      ],
      [
        "Araçta REMOTE_HMI kodlaması açık olmalı, CarPlay için SVS de. BMW Apps'siz gelen araçlarda A4A, A4A_REMOTE_APPS, TERMINAL_UI ve CONNECTED_DRIVE da gerekebilir. Kodlama bilen biri açabilir.",
        "REMOTE_HMI must be active in the car's coding, and SVS too for CarPlay. Cars that came without BMW Apps may also need A4A, A4A_REMOTE_APPS, TERMINAL_UI and CONNECTED_DRIVE. Someone who codes BMWs can turn them on.",
        "REMOTE_HMI muss in der Codierung des Autos aktiv sein, für CarPlay auch SVS. Autos ohne BMW Apps brauchen vielleicht auch A4A, A4A_REMOTE_APPS, TERMINAL_UI und CONNECTED_DRIVE. Jemand, der BMWs codiert, kann sie einschalten.",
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
            "Öffne die CIC-HIGH-Seite und wähle Paket und Version.",
          ],
          [
            "Sertifika ve anahtar dosyalarınızı seçin. CarPlay araçta zaten kuruluysa ve yalnızca güncelliyorsanız dosya gerekmez: \"{cicModeUpdate}\" seçeneğini seçin.",
            "Select your certificate and key files. If CarPlay is already in the car and you only update it, no files are needed: choose \"{cicModeUpdate}\".",
            "Wähle deine Zertifikat- und Schlüsseldateien. Ist CarPlay schon im Auto und du aktualisierst es nur, brauchst du keine Dateien: wähle \"{cicModeUpdate}\".",
          ],
          [
            "USB belleği seçin, onay kutusunu işaretleyip \"{prepareCicUsbBtn}\" düğmesine basın. Bitince \"{usbEjectBtn}\"ı seçin.",
            "Choose the USB stick, tick the confirmation box and press \"{prepareCicUsbBtn}\". When it is done, select \"{usbEjectBtn}\".",
            "Wähle den USB-Stick, setz das Bestätigungshäkchen und drück \"{prepareCicUsbBtn}\". Wenn es fertig ist, wähle \"{usbEjectBtn}\".",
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
            "Warte, bis iDrive vollständig gestartet ist, dann steck den Stick in den USB-Anschluss im Handschuhfach. Der Anschluss in der Armlehne geht in manchen Autos nicht.",
          ],
          [
            "Ekranda bir menü çıkarsa kurulumu iDrive düğmesiyle seçin. Ünite kendiliğinden yeniden başlayana kadar belleği çıkarmayın.",
            "If a menu appears on the screen, choose the installation with the iDrive knob. Leave the stick in until the head unit restarts by itself.",
            "Erscheint ein Menü auf dem Bildschirm, wähle die Installation mit dem iDrive-Controller. Lass den Stick stecken, bis die Headunit von selbst neu startet.",
          ],
        ],
      },
      {
        title: ["Kurulumdan sonra", "After installing", "Nach der Installation"],
        steps: [
          [
            "Belleği çıkarın, telefonu torpido gözündeki USB girişine takın.",
            "Take the stick out and plug the phone into the USB port in the glovebox.",
            "Nimm den Stick heraus und steck das Telefon in den USB-Anschluss im Handschuhfach.",
          ],
          [
            "CD/Multimedya menüsünden Android Auto veya CarPlay'i açıp Connect'i seçin.",
            "Open Android Auto or CarPlay in the CD/Multimedia menu and select Connect.",
            "Öffne Android Auto oder CarPlay im Menü CD/Multimedia und wähle Connect.",
          ],
          [
            "Bir sorun olursa belleği bilgisayara takıp \"{cicReadLogsBtn}\" düğmesine basın.",
            "If something went wrong, plug the stick into the computer and press \"{cicReadLogsBtn}\".",
            "Wenn etwas schiefging, steck den Stick an den Computer und drück \"{cicReadLogsBtn}\".",
          ],
        ],
      },
      {
        title: ["Paketi kaldırma", "Removing the package", "Paket entfernen"],
        steps: [
          [
            "İçi boş, FAT32 bir USB bellek kullanın; sertifika gerekmez. CIC HIGH sayfasında paketi ve sürümü seçin, \"{cicModeUninstall}\" seçeneğini ve belleği seçin. Onay kutusunu işaretleyip \"{prepareCicUsbBtn}\" düğmesine basın, bitince \"{usbEjectBtn}\"ı seçin.",
            "Use an empty FAT32 stick; no certificate is needed. On the CIC HIGH page choose the package and the release, then \"{cicModeUninstall}\" and the stick. Tick the confirmation box and press \"{prepareCicUsbBtn}\". When it is done, select \"{usbEjectBtn}\".",
            "Nimm einen leeren FAT32-Stick; ein Zertifikat ist nicht nötig. Wähle auf der CIC-HIGH-Seite Paket und Version, dann \"{cicModeUninstall}\" und den Stick. Setz das Bestätigungshäkchen und drück \"{prepareCicUsbBtn}\". Wenn es fertig ist, wähle \"{usbEjectBtn}\".",
          ],
          [
            "iDrive tamamen açıldıktan sonra belleği torpido gözündeki USB girişine takın. Ekranda menü çıkarsa \"Uninstall CarPlay\"i seçin. Ünite kendiliğinden yeniden başlayana kadar belleği çıkarmayın.",
            "After iDrive has fully started, plug the stick into the USB port in the glovebox. If a menu appears, choose \"Uninstall CarPlay\". Leave the stick in until the head unit restarts by itself.",
            "Nachdem iDrive vollständig gestartet ist, steck den Stick in den USB-Anschluss im Handschuhfach. Erscheint ein Menü, wähle \"Uninstall CarPlay\". Lass den Stick stecken, bis die Headunit von selbst neu startet.",
          ],
        ],
      },
    ],
    problems: [
      {
        problem: ["\"Unsupported Version\" yazıyor", "It says \"Unsupported Version\"", "Es steht \"Unsupported Version\""],
        answer: [
          "Ünitenizin yazılım sürümü henüz desteklenmiyor. Projenin sayfasında desteklenen sürümlere bakın.",
          "Your head unit's software build is not supported yet. See the supported builds on the project's page.",
          "Der Softwarestand deiner Headunit wird noch nicht unterstützt. Sieh auf der Seite des Projekts nach den unterstützten Ständen.",
        ],
      },
      {
        problem: ["USB belleği takınca hiçbir şey olmuyor", "Nothing happens when the stick is plugged in", "Beim Einstecken des Sticks passiert nichts"],
        answer: [
          "Torpido gözündeki girişi kullanın, belleğin FAT32 olduğunu kontrol edin ve iDrive tamamen açıldıktan sonra takın.",
          "Use the glovebox port, check that the stick is FAT32, and plug it in after iDrive has fully started.",
          "Nimm den Anschluss im Handschuhfach, prüf, dass der Stick FAT32 ist, und steck ihn ein, nachdem iDrive vollständig gestartet ist.",
        ],
      },
      {
        problem: ["Kuruldu ama menüde görünmüyor", "It is installed but not in the menu", "Es ist installiert, aber nicht im Menü"],
        answer: ["REMOTE_HMI kodlaması kapalıdır, açtırın.", "The REMOTE_HMI coding is off. Have it turned on.", "Die REMOTE_HMI-Codierung ist aus. Lass sie einschalten."],
      },
      {
        problem: ["Telefon şarj oluyor ama CarPlay başlamıyor", "The phone charges but CarPlay does not start", "Das Telefon lädt, aber CarPlay startet nicht"],
        answer: [
          "Başka bir veri kablosu deneyin, telefonun kilidini açık tutun ve \"Güven\" sorusunu 1-2 dakika bekleyin.",
          "Try another data cable, keep the phone unlocked and give the \"Trust\" question a minute or two.",
          "Probier ein anderes Datenkabel, lass das Telefon entsperrt und gib der \"Vertrauen\"-Frage ein, zwei Minuten.",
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
    word: ["ENET kablosu", "ENET cable", "ENET-Kabel"],
    meaning: [
      "Arabanın OBD soketini bilgisayarın ağ girişine bağlayan kablo.",
      "A cable from the car's OBD socket to the computer's network port.",
      "Ein Kabel von der OBD-Buchse des Autos zum Netzwerkanschluss des Computers.",
    ],
  },
  {
    word: ["OBD soketi", "OBD socket", "OBD-Buchse"],
    meaning: [
      "Servisin arıza okuyucu taktığı soket. Sürücü tarafında, direksiyonun altındadır.",
      "The socket a workshop plugs its diagnostic tool into. It is on the driver's side, under the steering wheel.",
      "Die Buchse, in die eine Werkstatt ihr Diagnosegerät steckt. Sie sitzt auf der Fahrerseite unter dem Lenkrad.",
    ],
  },
  {
    word: ["SSH", "SSH", "SSH"],
    meaning: [
      "Üniteye bilgisayardan bağlanma yolu. Çoğu araçta fabrikadan kapalı gelir.",
      "The way a computer logs in to the head unit. It is closed from the factory in most cars.",
      "Der Weg, auf dem sich ein Computer an der Headunit anmeldet. In den meisten Autos ist er ab Werk zu.",
    ],
  },
  {
    word: ["Root parolası", "Root password", "Root-Passwort"],
    meaning: [
      "SSH ile girişte sorulan parola. Telefonunuzun veya BMW hesabınızın parolası değildir. Bilmiyorsanız SSH'yi açan kişiye sorun.",
      "The password SSH asks for. It is not your phone's or your BMW account's password. If you do not know it, ask whoever opened SSH.",
      "Das Passwort, das SSH verlangt. Es ist nicht das Passwort deines Telefons oder deines BMW-Kontos. Kennst du es nicht, frag die Person, die SSH geöffnet hat.",
    ],
  },
  {
    word: ["Kodlama", "Coding", "Codierung"],
    meaning: [
      "Arabanın gizli ayarlarını E-Sys veya BimmerCode gibi bir programla değiştirmek. Bu uygulama kodlama yapmaz.",
      "Changing the car's hidden settings with a tool such as E-Sys or BimmerCode. This app does not code.",
      "Die versteckten Einstellungen des Autos mit einem Werkzeug wie E-Sys oder BimmerCode ändern. Diese App codiert nicht.",
    ],
  },
  {
    word: ["FSC kodu", "FSC code", "FSC-Code"],
    meaning: [
      "CarPlay ve navigasyon gibi özellikleri o arabada açan BMW etkinleştirme kodu.",
      "BMW's activation code that unlocks features such as CarPlay and navigation in that one car.",
      "BMWs Freischaltcode, der Funktionen wie CarPlay und Navigation in genau diesem Auto freischaltet.",
    ],
  },
  {
    word: ["FAT32", "FAT32", "FAT32"],
    meaning: [
      "USB belleğin biçimi. Belleği bilgisayarda FAT32 olarak biçimlendirmek içindeki her şeyi siler.",
      "The format of a USB stick. Formatting a stick as FAT32 on your computer erases everything on it.",
      "Das Format eines USB-Sticks. Wenn du einen Stick auf dem Computer als FAT32 formatierst, wird alles darauf gelöscht.",
    ],
  },
];
