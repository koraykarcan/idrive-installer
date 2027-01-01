export type Lang = "tr" | "en" | "de";

export function isLang(value: string | null | undefined): value is Lang {
  return value === "tr" || value === "en" || value === "de";
}

const STORAGE_KEY = "idrive-installer-lang";

const translations = {
  tr: {
    appTitle: "iDrive Installer",
    appSubtitle: "Araç Ünitesi Kurulum Aracı",
    langLabel: "Dil",
    themeLight: "Açık Tema",
    themeDark: "Koyu Tema",
    themeToggleAria: "Temayı değiştir",

    // Sidebar
    navUnits: "Araç Üniteleri",
    navTools: "Araçlar & Sistem",
    navEntrynav2: "EntryNav2",
    navNbt: "NBT",
    navNbtevo: "NBT EVO",
    navNbtevoId4: "NBT EVO iDrive 4",
    navCic: "CIC HIGH",
    navSshOpen: "SSH Aç",
    navExtraApps: "Ek Uygulamalar",
    navLogs: "Kayıtlar",
    navAbout: "Hakkında",

    // How to install
    navGuide: "Nasıl Kurulur",
    guideTitle: "Nasıl kurulur?",
    guideDesc: "İlk kez kuruyorsanız buradan başlayın. Bu sayfa internet olmadan da açılır.",
    guideLink: "İlk kez mi kuruyorsunuz? Adım adım rehber",
    guideFirstTitle: "İlk kez mi kuruyorsunuz?",
    guideFirstBody: "Ne gerektiğini ve hangi adımı ne zaman yapacağınızı rehberde bulabilirsiniz.",
    guideOpen: "Rehberi aç",
    guidePickUnit: "Ünitenizi seçin",
    guideWarningTitle: "Başlamadan önce okuyun",
    guideNeed: "Gerekenler",
    guideProblems: "Bir şey ters giderse",
    guideLinksHint: "Projelerin kendi sayfaları (İngilizce, internet gerekir):",
    guideGlossary: "Bu kelimeler ne demek?",

    // Unit finder
    navAria: "Gezinme",
    navIdentify: "Ünitemi Bul",
    identifyTitle: "Hangi ünite var?",
    identifyDesc:
      "Her paket tek bir üniteye uyar. Arabanızdakini bilmiyorsanız aşağıdaki yollardan biriyle öğrenin.",
    identifyNotSure: "Ünitenizden emin değil misiniz?",
    identifyMapTitle: "Harita adından bul (kablo gerekmez)",
    identifyMapSubtitle: "Her ünite farklı bir harita kullanır; haritanın adı üniteyi söyler.",
    identifyMapStep1: "Araçta MENU düğmesine basıp Navigasyon'u açın.",
    identifyMapStep2:
      "OPTION düğmesine basın, listenin altındaki \"Navigasyon sistemi sürümü\"nü seçin. Bazı araçlarda Ayarlar > Konum ve sürüm altındadır.",
    identifyMapStep3:
      "Harita adındaki kelimeyi aşağıdan seçin veya ekranda yazanı kutuya girin.",
    identifyTextLabel: "Ekranda yazan",
    identifyTextPlaceholder: "Örnek: Road Map EUROPE Next 2022-1 veya NBT_O16255A",
    identifyYourUnit: "Üniteniz:",
    identifyOpenPage: "{unit} sayfasını aç",
    identifyMapHint:
      "Kurulumdan önce uygulama üniteye bağlanıp bunu bir kez daha doğrular; uyuşmazsa hiçbir şey yazmaz.",
    identifyEvoHint: "NBT EVO'nun iki sayfası var: biri iDrive 5 ve 6, diğeri iDrive 4 için. iDrive 4 çoğunlukla 2015-2016 yapımı araçlarda bulunur ve paketi ayrıdır. Emin değilseniz ENET kablosuyla kontrol edin, uyumsuzsa program kurulumu durdurur.",
    identifyCicHint:
      "CIC HIGH kurulumu USB bellekle yapılır. Araçtaki kurulum dosyası yazılım sürümünüzü ayrıca denetler.",
    identifyUnsupportedTitle: "Bu ünite desteklenmiyor",
    identifyUnsupportedEntrynav:
      "Bu ilk nesil EntryNav. Adı EntryNav2'ye benzer ama farklı bir ünitedir; EntryNav2 paketleri bunda çalışmaz.",
    identifyUnsupportedChamp2: "Bu CHAMP2 (Business navigasyon). Bu uygulamada ona uygun paket yok.",
    identifyUnsupportedCcc: "Bu CCC. Bu uygulamada ona uygun paket yok.",
    identifyUnsupportedMgu: "Bu MGU (iDrive 7 veya sonrası). Bu uygulamada ona uygun paket yok.",
    identifyAmbiguous:
      "Yazdığınız metin birden fazla üniteye uyuyor. Yalnızca harita adını yazın veya aşağıdaki kabloyla bulma yolunu kullanın.",
    identifyNoMatch:
      "Bu metinden ünite anlaşılmıyor. Harita adını olduğu gibi yazın. ID5 ve ID6 yazısı yetmez, çünkü NBT EVO ve EntryNav2 aynı menüyü kullanır.",
    identifyCableTitle: "Kabloyla bul (en kesin yol)",
    identifyCableSubtitle:
      "ENET kablosunu takıp kontağı açın. Uygulama üniteye ne olduğunu sorar, hiçbir şeyi değiştirmez. Ünitede SSH açık olmalıdır. CIC HIGH bu yolla bulunamaz.",
    identifyScanBtn: "Tara ve bul",
    identifying: "Ünite tanınıyor...",
    identifyHostLabel: "IP adresi (isteğe bağlı)",
    identifyHostPlaceholder: "Taramada bulunur",
    identifyManualBtn: "Tanı",
    identifyPickOne: "Birden fazla cihaz bulundu. Ünitenizi seçin:",
    identifyUseMapName: "Üniteyi yukarıdaki harita adından da bulabilirsiniz.",
    connNoAdapter:
      "Bilgisayarda arabaya giden bir kablo bağlantısı bulunamadı. ENET kablosunun iki ucunu takın, kontağı açın, bir dakika bekleyip yeniden tarayın. Değişmezse başka bir kablo veya USB ağ adaptörü deneyin.",
    connNoAnswer:
      "Bilgisayarda kablo için uygun bir bağlantı var ama arabadan yanıt gelmedi. Kontağı açın, ENET kablosunun iki ucunu kontrol edin ve VPN açıksa kapatın. Bir dakika bekleyip yeniden tarayın.",
    connGatewayOnly:
      "Araba yanıt verdi, yani kablo ve kontak tamam. Ama ünite yanıt vermedi. iDrive tamamen açılana kadar bekleyip yeniden tarayın. Yine olmazsa ünitede SSH kapalı olabilir veya ünite başka bir adreste olabilir.",
    connSshClosed:
      "Bir cihaz yanıt verdi ama SSH kapalı. Bu, üniteniz veya ağdaki başka bir cihaz olabilir. iDrive yeni açıldıysa 2 dakika bekleyip yeniden tarayın. NBT ve NBT EVO için \"SSH Aç\" sayfasına bakın. EntryNav2'de bu uygulama SSH açamaz, BMW kodlaması yapan birine açtırın.",
    portSsh: "SSH yanıt veriyor",
    portNotSsh: "açık ama SSH değil",
    portRefused: "kapalı",
    portNoAnswer: "yanıt yok",
    identifyConfirmed: "Ünitenin kendisinden okundu:",
    identifyUnknownSystem: "Bağlantı kuruldu ancak desteklenen bir ünite değil:",
    identifyNoNavTitle: "Araçta navigasyon yok mu?",
    identifyNoNavBody:
      "Bir şasi numarası (VIN) sorgulama sitesinde aracınızın donanım kodlarına bakın. Kodlar seçenekleri daraltır; kesin sonuç için kabloyla bulun.",
    identifyCode609: "609 (Navigation Professional): CIC HIGH, NBT veya NBT EVO",
    identifyCode606: "606 (Navigation Business): genellikle EntryNav veya EntryNav2",
    identifyCode6u3: "6U3 (Live Cockpit Professional): MGU, desteklenmiyor",
    logsLevelAria: "Kayıt düzeyi filtresi",

    // Badges
    badgeBeta: "Beta",
    badgeCached: "Çevrimdışı hazır",
    badgeNotVerified: "Doğrulanmadı",
    badgeStable: "Normal (Stable)",
    badgePrerelease: "Deneme sürümü (Pre-release)",
    badgeRecommended: "Önerilen",
    badgeMatch: "Uyumlu",
    badgeMismatch: "Uyumsuz — Kurulum Engellendi",
    badgeFat32: "FAT32",
    badgeNotFat32: "FAT32 Değil",

    // Safety banner
    safetyTitle: "Araç Güvenlik Kontrolü",
    safetyBody:
      "İşlem öncesinde araç P konumunda, kontak açık, akü şarjı yeterli ve ENET/USB kablosu sağlam takılı olmalıdır. İşlem sırasında kontağı kapatmayın.",

    // Unit View headers
    unitEntrynav2Title: "EntryNav2 (iDrive 6 Giriş Seviyesi)",
    unitEntrynav2Desc: "SSH üzerinden Apple CarPlay veya Android Auto kurulumu.",
    unitNbtTitle: "NBT (iDrive 4)",
    unitNbtDesc: "SSH veya USB bellek üzerinden CarPlay & Android Auto kurulumu.",
    unitNbtevoTitle: "NBT EVO (iDrive 5 / 6)",
    unitNbtevoDesc: "SSH üzerinden CarPlay Advanced Settings veya NBT-AAD kurulumu.",
    unitNbtevoId4Title: "NBT EVO (iDrive 4)",
    unitNbtevoId4Desc: "SSH üzerinden Apple CarPlay ve Android Auto kurulumu. iDrive 5 ve 6 paketleri bu üniteye uymaz.",

    // Step 1: Discover & Connect
    step1Title: "1. Üniteyi Bul & Bağlan",
    discoverBtn: "Üniteyi Otomatik Bul",
    discovering: "Ağ taranıyor...",
    discoveredEmpty: "Henüz ünite bulunamadı. ENET kablosunu bağlayıp tekrar tarayın veya IP adresini elle girin.",
    discoveredCount: "cihazda SSH yanıt verdi",
    useCandidate: "Seç",
    hostLabel: "Ünite IP Adresi",
    portLabel: "SSH Portu",
    userLabel: "Kullanıcı Adı",
    passwordLabel: "SSH Parolası",
    passwordPlaceholder: "Parola (saklanmaz, kayıtlara yazılmaz)",
    passwordHintEvo: "Kilidi açılmış NBT EVO ünitelerinde parola boş bırakılabilir. Parola asla kaydedilmez.",
    passwordHintDefault: "Parola yalnızca bu işlem için bellekte tutulur; asla diske veya kayıtlara yazılmaz.",
    hostKeyLabel: "Beklenen SSH Anahtar Parmak İzi (TOFU)",
    hostKeyPlaceholder: "İlk bağlantıda otomatik doldurulur",
    hostKeyClear: "Temizle",
    tofuWarningTitle: "SSH Anahtarı Değişti veya Doğrulanmadı",
    tofuAcceptBtn: "Yeni Anahtarı Onayla ve Devam Et",

    // Step 2: Probe
    step2Title: "2. Uyumluluk Kontrolü",
    probeBtn: "Üniteyi Kontrol Et",
    probing: "Ünite denetleniyor...",
    probeNotRun: "Kuruluma geçmeden önce ünite uyumluluğunu doğrulayın.",
    probeDetected: "Algılanan Ünite",
    probeOs: "İşletim Sistemi",
    probeArch: "Mimari",
    probeHostKey: "SSH Parmak İzi",
    probeFreeSpace: "Boş Alan",
    probeExisting: "Mevcut Kurulum",
    probeNone: "Yok / Tespit edilmedi",
    probeUnknown: "Bilinmiyor",
    probeMismatchBlock:
      "Algılanan araç ünitesi seçili sekme ile uyuşmuyor. Üniteyi korumak için kurulum engellendi.",

    // Step 3: Package & Release
    step3Title: "3. Paket & Sürüm Seçimi",
    featureChoiceLabel: "Ne kurmak istiyorsunuz?",
    featureBothHint: "Bu paket CarPlay ve Android Auto'yu birlikte kurar.",
    transportLabel: "Kurulum Yöntemi",
    transportSsh: "SSH (ENET Kablosu)",
    transportUsb: "USB Bellek (SSH Gerektirmez)",
    channelsLabel: "Sürüm Kanalları",
    channelStable: "Normal (Stable)",
    channelBeta: "Beta",
    channelPrerelease: "Deneme sürümü (Pre-release)",
    refreshReleasesBtn: "Sürümleri Yenile",
    loadingReleases: "Sürümler yükleniyor...",
    noReleasesFound: "Seçili kanallarda uygun sürüm bulunamadı.",
    offlineNotice: "İnternet bağlantısı yok — yalnızca çevrimdışı önbellekteki sürümler gösteriliyor.",
    preDownloadBtn: "Önceden İndir (Çevrimdışı için)",
    downloading: "İndiriliyor...",
    downloadedOk: "Paket indirildi ve SHA-256 doğrulandı.",
    downloadedNotVerified:
      "Paket hazır ama doğrulanmadı: projenin bu dosya için yayımladığı bir SHA-256 değeri bilinmiyor.",
    releaseShaUnknown: "Bilinmiyor. Dosya doğrulanamaz.",
    releaseSha: "SHA-256",
    releaseSize: "Boyut",
    releaseNotesTitle: "Sürüm Notları",
    noReleaseNotes: "Sürüm notu bulunmuyor.",
    openOnGithub: "GitHub'da Aç",
    openWebsite: "Web sitesini aç",
    repoLinksTitle: "Geliştirici depoları",

    // Step 4: Install / Uninstall / Reboot
    step4Title: "4. Kur / Kaldır & Yeniden Başlat",
    untestedRiskCheck:
      "Bu beta kurulumun araç ünitesinde değişiklik yapacağını anlıyorum ve sorumluluğu kabul ediyorum.",
    installBtn: "Paketi Kur",
    installing: "Kuruluyor...",
    uninstallBtn: "Paketi Kaldır",
    uninstalling: "Kaldırılıyor...",
    rebootBtn: "Üniteyi Yeniden Başlat",
    rebooting: "Yeniden başlatılıyor...",
    rebootHint:
      "Ünite otomatik olarak yeniden başlatılmaz. Kurulum veya kaldırma sonrası hazır olduğunuzda manuel olarak yeniden başlatın.",
    prepareNbtUsbBtn: "NBT USB Belleğini Hazırla",
    preparingUsb: "USB bellek hazırlanıyor...",
    probeRequiredHint: "Kurulum için önce Adım 2'de uyumluluk kontrolünü tamamlayın.",
    releaseRequiredHint: "Devam etmek için Adım 3'te bir sürüm seçin.",
    riskCheckRequiredHint: "Devam etmek için yukarıdaki risk onay kutusunu işaretleyin.",
    busyElsewhereHint: "Başka bir ünite sayfasında kurulum veya kaldırma sürüyor. Bitmesini bekleyin.",

    // Check
    checkTitle: "Sorun mu var? Kontrol et",
    checkHint:
      "Uygulama yalnızca okur, ünitede hiçbir şey değiştirmez. Neyin çalıştığını, neyin çalışmadığını ve ne yapmanız gerektiğini gösterir. iDrive açıldıktan sonra en az 2 dakika bekleyin.",
    checkBtn: "Kontrol Et",
    checking: "Kontrol ediliyor...",
    checkStateOk: "Tamam",
    checkStateProblem: "Sorun",
    checkStateUnknown: "Bilinmiyor",
    checkStateNote: "Bilgi",

    // BMW online services
    onlineFixTitle: "BMW çevrimiçi hizmetlerini yeniden aç",
    onlineFixHint:
      "SSH kilit açma dosyası BMW'nin çevrimiçi bağlantısının kullandığı paket filtresini kapatır. Uygulama bu dosyanın başlangıç kaydını srm.cfg.off adıyla kenara alır, hiçbir şeyi silmez. Bundan sonra 31 numaralı port kapanır. Bu yüzden yalnızca 22 numaralı porttan çalışır: önce SSH'yi kalıcı yapın ve yukarıda 22 numaralı portu seçin.",
    onlineFixConfirm: "SSH 22 numaralı porttan yanıt veriyor. 31 numaralı portun kapanacağını biliyorum.",
    onlineFixBtn: "Çevrimiçi Hizmetleri Aç",
    onlineUndoTitle: "Çevrimiçi hizmet düzeltmesini geri al",
    onlineUndoHint:
      "SSH kilit açma dosyasının başlangıç kaydı srm.cfg.off adıyla kenarda duruyor. Geri alırsanız SSH yeniden 31 numaralı porttan da yanıt verir, ama BMW çevrimiçi hizmetleri yine çalışmaz.",
    onlineUndoConfirm: "BMW çevrimiçi hizmetlerinin yeniden duracağını biliyorum.",
    onlineUndoBtn: "Geri Al",
    onlineRunning: "Değiştiriliyor...",

    // Emergency USB stick
    offStickTitle: "iDrive sürekli yeniden mi başlıyor?",
    offStickHint:
      "Acil durum USB belleği takılıyken CarPlay / Android Auto kapalı kalır. Böylece paketi kaldırabilir veya yeniden kurabilirsiniz. Bellek için SSH gerekmez.",
    offStickOpenBtn: "Acil Durum USB Belleği...",
    offStickWrites:
      "Uygulama belleğe disable_aacp.txt adında boş bir dosya ekler. Bellekteki başka hiçbir şeyi silmez veya değiştirmez.",
    offStickBtn: "Acil Durum USB Belleğini Hazırla",

    // Logs of the head unit
    unitLogsTitle: "Sorun mu var? Kayıtları kaydet",
    unitLogsHint:
      "Uygulama ünitenin kayıtlarını bu bilgisayara zip dosyası olarak kaydeder. Kimseye göndermez, ünitede hiçbir şey değiştirmez. Tanıdığı kişisel verileri siler (şasi numarası, telefon adları, numaralar, adresler, parolalar). Paylaşmadan önce zip dosyasına yine de bakın.",
    unitLogsHintEvo:
      "Android Auto'da \"Save logs to USB\" veya \"Disable logging\" işaretliyse burada kaydı bulunmaz.",
    unitLogsHintId4:
      "Kayıtları, üniteyi yeniden başlatmadan önce kaydedin. Yeniden başlatınca SSH kapanabilir.",
    unitLogsHintEntrynav2:
      "Android Auto yalnızca kendi menüsünde \"Keep logs\" işaretliyken kayıt tutar.",
    unitLogsBtn: "Ünite Kayıtlarını Kaydet",
    unitLogsSaving: "Kayıtlar okunuyor...",
    unitLogsLook: "Paylaşmadan önce zip dosyasına bakın.",
    unitLogsMissing: "Zip dosyasında olmayanlar:",

    // USB Picker
    usbTitle: "USB Bellek Seçimi",
    usbRefreshBtn: "USB Sürücüleri Yenile",
    usbScanning: "USB sürücüler taranıyor...",
    usbEmpty: "Çıkarılabilir USB bellek bulunamadı. FAT32 biçimli bir USB bellek takıp yenileyin.",
    usbEjectBtn: "Güvenli Çıkar",
    usbEjecting: "Çıkarılıyor...",
    usbFat32Warn: "Seçili sürücü FAT32 değil. Araç ünitesi yalnızca FAT32 USB bellekleri okuyabilir.",

    // CIC View
    cicTitle: "CIC HIGH (USB Kurulumu)",
    cicDesc: "CIC HIGH araç ünitesi için USB bellek üzerinden Android Auto (AAPlugin) veya Apple CarPlay (CPPlugin) kurulumu.",
    cicStep1Title: "1. Paket & Sürüm Seçimi",
    cicStep2Title: "2. Sertifika & Anahtar Dosyaları",
    cicCertAaNote:
      "AAPlugin için üçüncü taraf paketlerdeki gömülü sertifikalar asla kopyalanmaz. Kurulum için kendi sertifika ve özel anahtar dosyalarınızı seçmeniz gerekir.",
    cicCertCpNote:
      "CPPlugin (Apple CarPlay) için kendi MFi sertifika ve özel anahtar dosyalarınızı seçmeniz gerekir. CarPlay bu araçta zaten kuruluysa 3. adımda güncellemeyi seçin: o zaman dosya gerekmez.",
    cicUpdateNote:
      "Güncellemede dosya gerekmez. Araçtaki sertifika dosyaları ve ayarlarınız (direksiyon tarafı, isim, düğmeler) olduğu gibi kalır. Bunu yalnızca CarPlay bu araçta zaten kuruluysa seçin.",
    certPathLabel: "Sertifika Dosyası",
    keyPathLabel: "Özel Anahtar Dosyası",
    browseBtn: "Gözat...",
    clearBtn: "Temizle",
    notSelected: "Seçilmedi",
    cicStep3Title: "3. USB Bellek Hazırlama",
    cicModeLabel: "İşlem Türü",
    cicModeInstall: "Kurulum USB'si Hazırla",
    cicModeUpdate: "Güncelleme USB'si Hazırla (CarPlay zaten kurulu)",
    cicModeUninstall: "Kaldırma USB'si Hazırla",
    prepareCicUsbBtn: "CIC USB Belleğini Hazırla",
    cicStep4Title: "4. Araçtan Dönünce Kayıtları Oku",
    cicReadLogsDesc:
      "USB belleği araca takıp işlem tamamlandıktan sonra bilgisayarınıza geri takın ve CIC kayıtlarını okuyun.",
    cicReadLogsBtn: "Araçtan Dönünce Kayıtları Oku",
    readingCicLogs: "USB kayıtları okunuyor...",
    cicLogsPrivacyNote:
      "Kayıtlarda şasi numarası (VIN), MAC adresleri ve telefon adları bulunabilir. Paylaşmadan önce kontrol edin.",

    // Extra Apps View
    extraTitle: "Ek Uygulamalar (Başkalarının Yaptığı)",
    extraDesc:
      "Bu programlar bu uygulamaya ait değildir, onları başkaları yapar. Uygulama yalnızca resmi kurulum programını indirir, denetler ve açar.",
    deckWhat:
      "My Vehicle menüsüne başka menüler ekler: göstergeler, hızlanma ölçümü, motor arıza kodları, motor yazılımı ayarları ve renkler. CarPlay veya Android Auto kurmaz.",
    deckUnits:
      "Yalnızca iDrive 6'lı NBT EVO ve EntryNav2 için. iDrive 4, NBT ve CIC için değil. Proje iDrive 5'ten söz etmiyor.",
    deckWarnTitle: "Önce bunları okuyun",
    deckWarnOthers:
      "Programı başkaları yapar. Lisansı parçaya göre değişir: 0.8.1 sürümünün kendi parçaları MIT lisanslıdır, CarPlayDeck yalnızca ticari olmayan kullanım içindir. Bundan sonra eklenen parçalarda resmi sürümü yalnızca kişisel olarak kullanabilirsiniz. Sorularınızı ve hataları o projeye iletin.",
    deckWarnUnit:
      "Ünitenizin yazılımını değiştirir. 0.8.0 sürümü bazı NBT EVO'ları sürekli yeniden başlattı ve geri çekildi. Yapan kişi, 0.8.1 sürümü çıktığında değişikliklerinin araçta henüz denenmediğini yazdı.",
    deckWarnDriving:
      "Motor ayarları, çekiş ayarı ve ışık işlevleri aracın davranışını değiştirir. Bunları yalnızca araç park halindeyken ve kendi sorumluluğunuzda kullanın.",
    deckWarnCarPlay:
      "Bu uygulamayla CarPlay veya Android Auto kurduysanız CarPlayDeck'i işaretlemeyin. NBT EVO'da CarPlay Advanced ile aynı dosyaları kullanır: biri diğerinin yerine geçer, birini kaldırmak diğerini de kaldırır. Orada \"Select all\" düğmesi onu da işaretler.",
    deckWarnTogether:
      "İki programı aynı anda kullanmayın. Kurulum programı açıkken bu uygulama kurmaz, kaldırmaz, üniteyi yeniden başlatmaz ve ünite kayıtlarını okumaz. Hangi ünitenin bağlı olduğunu denetlemek çalışmaya devam eder, çünkü bu yalnızca okur. Elle açtığınız bir kurulum programını bu uygulama göremez.",
    deckWarnLost:
      "Kurulum programı hata verirse veya bağlantı koparsa kontağı açık tutun ve 5 dakika bekleyin. Başlattığı işlem ünitede sürüyor veya geri alınıyor olabilir.",
    deckWarnRemove:
      "Bu uygulamadaki kaldırma iDriveDeck'i kaldırmaz. Bunun için iDriveDeck'in kendi kurulum programını kullanın.",
    deckStepsTitle: "Nasıl yapılır",
    deckStep1:
      "Arabayı P konumuna alın, kontağı açın ve ENET kablosunu takın. NBT EVO'da önce SSH'yi arabada açın (SSH Aç sayfası). Bavarian SSH Client bunun için internet ister: bilgisayarı telefonunuzun internetine bağlayın. EntryNav2'de ünitenin SSH parolası gerekir.",
    deckStep2:
      "Aşağıdaki düğmeye basın. Kurulum programı açık değilse bunun için internet gerekir, telefonunuzun interneti yeter. Onu evde açıp açık da bırakabilirsiniz.",
    deckStep3:
      "Kurulum programının sayfası tarayıcınızda açılır ve İngilizcedir. Windows'ta boş bir siyah pencere de açılabilir, onu kapatmayın.",
    deckStep4:
      "O sayfada önce \"Check compatibility\" ile denetleyin, sonra istediğiniz menüleri seçin.",
    deckStep5:
      "Bitince o sayfada \"Quit\" düğmesine basın. Sekmeyi kapatmak programı kapatmaz. Sekmeyi yanlışlıkla kapattıysanız aşağıdaki düğmeye yeniden basın.",
    deckConfirm:
      "Okudum. Bu programın başkalarına ait olduğunu, üniteyi değiştirdiğini ve riskin bana ait olduğunu biliyorum.",
    deckOpenBtn: "İndir, denetle ve aç",
    deckOpening: "İndiriliyor ve denetleniyor...",
    deckLost:
      "Uygulama, kurulum programının Quit ile kapandığını görmedi. Başlattığı işlem ünitede hâlâ sürüyor olabilir. Kontağı açık tutun ve 5 dakika bekleyin.",
    deckChecked:
      "Dosya yalnızca projenin GitHub sayfasından gelir. SHA-256 değeri GitHub'dakiyle aynı değilse veya GitHub bir değer vermezse açılmaz. Bu yalnızca dosyanın GitHub'daki dosya olduğunu gösterir, güvenli olduğunu göstermez.",
    deckLinux:
      "iDriveDeck'in Linux için kurulum programı yok. Bu sayfa yalnızca projenin sayfasını açabilir. Kurulum için macOS veya Windows bilgisayar gerekir.",
    deckProjectBtn: "Projenin sayfası",
    deckReleasesBtn: "Sürümler sayfasını aç",
    deckRecoveryBtn: "0.8.0 için kurtarma aracı",
    deckRecoveryHint:
      "Üniteniz 0.8.0 sürümünden sonra sürekli yeniden başlıyorsa önce projenin kurtarma aracını kullanın. 0.7.22 sürümünün sayfasındadır: iDriveDeck-Recovery. Yapan kişi orada aracın arabada henüz denenmediğini yazıyor.",
    deckCardDesc:
      "Göstergeler, arıza kodları ve başka menüler ekleyen ayrı bir program. Bu uygulamaya ait değildir.",
    deckCardBtn: "Ek Uygulamalar sayfasını aç",
    // SSH Open View
    sshOpenTitle: "SSH Erişimi Aç",
    sshOpenDesc: "NBT ve NBT EVO araç ünitelerinde SSH erişimini etkinleştirme araçları.",
    sshNbtCardTitle: "NBT (iDrive 4) — USB ile SSH Açma",
    sshNbtCardDesc:
      "HU Tool ile oluşturduğunuz kendi NBT_SSH.BIN dosyanızı seçin ve FAT32 USB belleğe yazın. Bu uygulama NBT_SSH.BIN dosyasını içermez.",
    sshNbtValinetNote:
      "Not: valinet/nbt-aacp paketi SSH açmadan doğrudan USB bellek üzerinden kurulabilir.",
    nbtBinLabel: "Yerel NBT_SSH.BIN Dosyası",
    writeNbtSshBtn: "NBT_SSH.BIN Dosyasını USB'ye Yaz",
    writingUsb: "USB'ye yazılıyor...",
    permanentTitle: "SSH'yi kalıcı yap",
    permanentHint:
      "Bellek SSH'yi yalnızca 31 numaralı portta açar. Bu adım üniteye bir ayar kaydeder (SYS_DEBUG = 1). Araba uyuduktan sonra SSH 22 numaralı porttan yanıt vermelidir. Bundan sonra root SSH erişimi ENET tarafında aynı parolayla sürekli açık kalır ve BMW arıza tespiti bununla ilgili bir kayıt gösterebilir. Uygulama bu ayarı geri alamaz. Yalnızca orijinal NBT içindir. SSH bellekle açıldıktan sonra, bellek ve ENET kablosu takılıyken basın.",
    permanentBtn: "SSH'yi Kalıcı Yap",
    permanentRunning: "Çalışıyor... Kontağı kapatmayın",

    sshEvoCardTitle: "NBT EVO — SSH Açma Seçenekleri",
    sshEvoOptATitle: "Seçenek A: Bavarian SSH Client (Geçici)",
    sshEvoOptADesc:
      "Ünite yeniden başlatılana kadar geçici SSH erişimi açar. Geliştiricisi kalıcı bir şey yazmadığını söylüyor. iDrive 4'te çalıştığı doğrulanmadı. Windows, macOS ve Linux için SHA-256 doğrulamalı çalıştırılır.",
    launchBavarianBtn: "Bavarian SSH Client'ı Başlat",
    launching: "Başlatılıyor...",

    sshEvoOptBTitle: "Seçenek B: NBT-Evo SSH Unlocker — Xayanix (Kalıcı, riskli)",
    sshEvoOptBDesc:
      "Üniteye yazarak SSH'yi kalıcı açar veya yeniden kapatır. Bazı araç sahiplerinde yarım kalan bir denemeden sonra ekran karardı ve ses kesildi, 007.xxx yazılımlı ünitelerde de. Program bu aracı yalnızca 007.xxx yazılımda (iDrive 5/6) açar, ama bu bir güvence değildir. iDrive 4'te kullanılamaz. Önce Test düğmesine basın ve yalnızca Test ünitenin durumunu normal bulursa devam edin. İşi bitince penceresini kapatın: açık kaldıkça kurulum ve kaldırma başlatılmaz.",
    sshEvoOptBBlackTitle: "Bu araçtan sonra ekran karardıysa veya ses yoksa",
    sshEvoOptBBlackBody:
      "Unlock SSH veya Restore factory düğmesine yeniden basmayın, ikisi de üniteye yazar. Aküyü şarj cihazına, ENET kablosunu bilgisayara bağlı tutun. Araçta Detect, sonra Test düğmesine basın. Test etkin 026300 hatası veya energy=03 gösterirse Exit transport mode düğmesine basıp EXIT yazın. Ünite yeniden başlayabilir. Aracın geliştiricisi bu düğmeyi henüz gerçek bir ünitede doğrulamadı. Düğme işe yaramazsa durun ve BMW ISTA ile \"Delete transport mode\" işlemini yaptırın.",
    gatewayIpLabel: "Ağ Geçidi (Gateway) IP Adresi (İsteğe bağlı)",
    gatewayIpPlaceholder: "Boş bırakılırsa otomatik bulunur (örn. 169.254.199.99)",
    launchXayanixBtn: "Xayanix EVO SSH Unlocker'ı Başlat",

    // Logs View
    logsTitle: "Oturum Kayıtları",
    logsDesc:
      "Uygulamanın tüm ağ, USB, SSH ve paket doğrulama kayıtları. Kaydederken uygulama tanıdığı kişisel verileri siler. Paylaşmadan önce dosyaya yine de bakın.",
    logsFilterAll: "Tümü",
    logsSearchPlaceholder: "Kayıtlarda ara...",
    logsClearBtn: "Temizle",
    logsSaveBtn: "Kayıtları Kaydet",
    logsEmpty: "Görüntülenecek kayıt bulunmuyor.",
    logsSavedMsg: "Kayıtlar kaydedildi:",
    logsShowMoreBtn: "Daha fazla göster",

    // About View
    aboutTitle: "Hakkında",
    aboutDesc: "Çapraz platform araç ünitesi paket kurulum ve yönetim aracı.",
    aboutInfoTitle: "Uygulama Bilgileri",
    aboutVersion: "Sürüm",
    aboutPlatform: "Platform",
    aboutRepo: "Depo",
    aboutLogFile: "Kayıt Dosyası",
    aboutCacheDir: "Önbellek Klasörü",
    aboutOpenRepo: "GitHub Deposunu Aç",

    updaterTitle: "Uygulama Güncellemesi",
    updaterDesc: "koraykarcan/idrive-installer için yeni sürümleri denetleyin.",
    updaterCheckBtn: "Güncellemeleri Denetle",
    updaterChecking: "Güncellemeler denetleniyor...",
    updaterUpToDate: "Uygulama güncel.",
    updaterAvailable: "Yeni sürüm bulundu:",
    updaterDownloadInstallBtn: "İndir ve Kur",
    updaterInstalling: "Güncelleme indiriliyor ve kuruluyor...",
    updaterRelaunchBtn: "Uygulamayı Yeniden Başlat",
    updaterReadyRelaunch: "Güncelleme kuruldu. Değişikliklerin geçerli olması için yeniden başlatın.",
    updaterRelaunchFailed: "Uygulama yeniden başlatılamadı. Kapatıp kendiniz açın.",
    updaterUnavailable: "Güncelleme denetlenemedi (çevrimdışı veya imzasız geliştirme derlemesi olabilir).",

    creditsTitle: "Üçüncü Taraf Katkıda Bulunanlar & Bildirimler",
    creditsIntro:
      "Bu araç aşağıdaki projelere ve topluluk geliştiricilerine güvenir. Her paket kendi lisansına tabidir ve kullanıcı adına doğrudan ilgili depodan indirilir.",
    disclaimerText:
      "Bu uygulama bağımsız bir açık kaynak araçtır; BMW AG, MINI veya Apple Inc. ile hiçbir bağlantısı veya onayı yoktur.",
  },

  en: {
    appTitle: "iDrive Installer",
    appSubtitle: "Head Unit Installation Utility",
    langLabel: "Language",
    themeLight: "Light Theme",
    themeDark: "Dark Theme",
    themeToggleAria: "Toggle color theme",

    // Sidebar
    navUnits: "Head Units",
    navTools: "Tools & System",
    navEntrynav2: "EntryNav2",
    navNbt: "NBT",
    navNbtevo: "NBT EVO",
    navNbtevoId4: "NBT EVO iDrive 4",
    navCic: "CIC HIGH",
    navSshOpen: "Open SSH",
    navExtraApps: "Extra Apps",
    navLogs: "Logs",
    navAbout: "About",

    // How to install
    navGuide: "How to Install",
    guideTitle: "How to install",
    guideDesc: "Start here if this is your first time. This page also opens without internet.",
    guideLink: "First time installing? Step-by-step guide",
    guideFirstTitle: "First time installing?",
    guideFirstBody: "The guide shows what you need and what to do when.",
    guideOpen: "Open the guide",
    guidePickUnit: "Choose your head unit",
    guideWarningTitle: "Read this before you start",
    guideNeed: "What you need",
    guideProblems: "If something goes wrong",
    guideLinksHint: "The projects' own pages (internet needed):",
    guideGlossary: "What do these words mean?",

    // Unit finder
    navAria: "Navigation",
    navIdentify: "Find My Unit",
    identifyTitle: "Which head unit do I have?",
    identifyDesc:
      "Each package fits one head unit only. If you don't know yours, use one of the ways below.",
    identifyNotSure: "Not sure which unit you have?",
    identifyMapTitle: "Find it by map name (no cable needed)",
    identifyMapSubtitle: "Each head unit uses its own map, so the map's name tells you the unit.",
    identifyMapStep1: "In the car, press MENU and open Navigation.",
    identifyMapStep2:
      "Press OPTION and choose \"Navigation system version\" at the end of the list. In some cars it is under Settings > Position and version.",
    identifyMapStep3: "Pick the word in the map's name below, or type what the screen says.",
    identifyTextLabel: "What the screen says",
    identifyTextPlaceholder: "Example: Road Map EUROPE Next 2022-1 or NBT_O16255A",
    identifyYourUnit: "Your head unit:",
    identifyOpenPage: "Open the {unit} page",
    identifyMapHint:
      "Before installing, the app connects to the unit and checks this again. If it doesn't match, nothing is written.",
    identifyEvoHint: "NBT EVO has two pages: one for iDrive 5 and 6, and one for iDrive 4, which is mostly found in cars from 2015 and 2016 and has a package of its own. If you are not sure, check with the ENET cable; the app stops if it does not fit.",
    identifyCicHint:
      "CIC HIGH is installed from a USB stick. The installer in the car also checks your software version.",
    identifyUnsupportedTitle: "This head unit is not supported",
    identifyUnsupportedEntrynav:
      "This is the first-generation EntryNav. Its name is close to EntryNav2 but it is a different unit, and EntryNav2 packages do not work on it.",
    identifyUnsupportedChamp2: "This is CHAMP2 (Business navigation). This app has no package for it.",
    identifyUnsupportedCcc: "This is CCC. This app has no package for it.",
    identifyUnsupportedMgu: "This is MGU (iDrive 7 or later). This app has no package for it.",
    identifyAmbiguous:
      "That text fits more than one head unit. Type only the map's name, or use the cable method below.",
    identifyNoMatch:
      "That text doesn't show which unit it is. Type the map's name exactly as shown. ID5 or ID6 is not enough, because NBT EVO and EntryNav2 use the same menus.",
    identifyCableTitle: "Find it by cable (most certain)",
    identifyCableSubtitle:
      "Connect the ENET cable and turn the ignition on. The app asks the unit what it is and changes nothing. SSH must be open on the unit. CIC HIGH cannot be found this way.",
    identifyScanBtn: "Scan and Identify",
    identifying: "Identifying...",
    identifyHostLabel: "IP address (optional)",
    identifyHostPlaceholder: "Found by scanning",
    identifyManualBtn: "Identify",
    identifyPickOne: "More than one device was found. Choose your head unit:",
    identifyUseMapName: "You can also find the unit by its map name above.",
    connNoAdapter:
      "No cable connection to a car was found on this computer. Plug in both ends of the ENET cable, turn the ignition on, wait a minute and scan again. If nothing changes, try another cable or USB network adapter.",
    connNoAnswer:
      "This computer has a connection that fits the cable, but the car did not answer. Turn the ignition on, check both ends of the ENET cable and turn off any VPN. Wait a minute and scan again.",
    connGatewayOnly:
      "The car answered, so the cable and the ignition are fine. But the head unit did not answer. Wait until iDrive has fully started and scan again. If that does not help, SSH may be closed on the unit, or the unit may have another address.",
    connSshClosed:
      "A device answered, but SSH is closed on it. It may be your head unit or another device on the network. If iDrive has only just started, wait 2 minutes and scan again. For NBT and NBT EVO, see the \"Open SSH\" page. This app cannot open SSH on EntryNav2: have someone who codes BMWs open it.",
    portSsh: "SSH answers",
    portNotSsh: "open, but not SSH",
    portRefused: "closed",
    portNoAnswer: "no answer",
    identifyConfirmed: "Read from the unit itself:",
    identifyUnknownSystem: "Connected, but this is not a supported head unit:",
    identifyNoNavTitle: "No navigation in the car?",
    identifyNoNavBody:
      "Look up your car's equipment codes on a VIN decoder site. They narrow it down; use the cable method to be certain.",
    identifyCode609: "609 (Navigation Professional): CIC HIGH, NBT or NBT EVO",
    identifyCode606: "606 (Navigation Business): usually EntryNav or EntryNav2",
    identifyCode6u3: "6U3 (Live Cockpit Professional): MGU, not supported",
    logsLevelAria: "Log level filter",

    // Badges
    badgeBeta: "Beta",
    badgeCached: "Cached offline",
    badgeNotVerified: "Not verified",
    badgeStable: "Stable",
    badgePrerelease: "Pre-release",
    badgeRecommended: "Recommended",
    badgeMatch: "Compatible",
    badgeMismatch: "Mismatch — Install Blocked",
    badgeFat32: "FAT32",
    badgeNotFat32: "Not FAT32",

    // Safety banner
    safetyTitle: "Vehicle Safety Checklist",
    safetyBody:
      "Before proceeding, ensure the vehicle is in Park (P), ignition is ON, battery voltage is sufficient, and the ENET/USB cable is firmly connected. Do not turn off ignition during installation.",

    // Unit View headers
    unitEntrynav2Title: "EntryNav2 (iDrive 6 Entry)",
    unitEntrynav2Desc: "Install Apple CarPlay or Android Auto over SSH.",
    unitNbtTitle: "NBT (iDrive 4)",
    unitNbtDesc: "Install CarPlay & Android Auto over SSH or USB stick.",
    unitNbtevoTitle: "NBT EVO (iDrive 5 / 6)",
    unitNbtevoDesc: "Install CarPlay Advanced Settings or NBT-AAD over SSH.",
    unitNbtevoId4Title: "NBT EVO (iDrive 4)",
    unitNbtevoId4Desc: "Install Apple CarPlay and Android Auto over SSH. The packages for iDrive 5 and 6 do not fit this unit.",

    // Step 1: Discover & Connect
    step1Title: "1. Find & Connect Head Unit",
    discoverBtn: "Auto-Discover Unit",
    discovering: "Scanning network...",
    discoveredEmpty: "No head units found yet. Connect your ENET cable and scan again, or enter the IP manually.",
    discoveredCount: "device(s) answered with SSH",
    useCandidate: "Select",
    hostLabel: "Head Unit IP Address",
    portLabel: "SSH Port",
    userLabel: "Username",
    passwordLabel: "SSH Password",
    passwordPlaceholder: "Password (never stored or logged)",
    passwordHintEvo: "Password can be left blank on unlocked NBT EVO units. Never stored or logged.",
    passwordHintDefault: "Password is kept in memory only for this operation; never written to disk or logs.",
    hostKeyLabel: "Expected SSH Host Key Fingerprint (TOFU)",
    hostKeyPlaceholder: "Auto-filled on first probe",
    hostKeyClear: "Clear",
    tofuWarningTitle: "SSH Host Key Changed or Unverified",
    tofuAcceptBtn: "Accept New Host Key & Continue",

    // Step 2: Probe
    step2Title: "2. Compatibility Check",
    probeBtn: "Probe Head Unit",
    probing: "Probing head unit...",
    probeNotRun: "Run a read-only compatibility probe before installing.",
    probeDetected: "Detected Unit",
    probeOs: "Operating System",
    probeArch: "Architecture",
    probeHostKey: "SSH Fingerprint",
    probeFreeSpace: "Free Space",
    probeExisting: "Existing Install",
    probeNone: "None detected",
    probeUnknown: "Unknown",
    probeMismatchBlock:
      "The detected head unit does not match the selected tab. Installation is blocked to protect the unit.",

    // Step 3: Package & Release
    step3Title: "3. Package & Release Selection",
    featureChoiceLabel: "What do you want to install?",
    featureBothHint: "This package installs CarPlay and Android Auto together.",
    transportLabel: "Install Method",
    transportSsh: "SSH (ENET Cable)",
    transportUsb: "USB Stick (No SSH Required)",
    channelsLabel: "Release Channels",
    channelStable: "Stable",
    channelBeta: "Beta",
    channelPrerelease: "Pre-release",
    refreshReleasesBtn: "Refresh Releases",
    loadingReleases: "Loading releases...",
    noReleasesFound: "No matching releases found for the selected channels.",
    offlineNotice: "No internet connection — showing locally cached offline releases only.",
    preDownloadBtn: "Pre-download (For Offline Use)",
    downloading: "Downloading...",
    downloadedOk: "Package downloaded and SHA-256 verified.",
    downloadedNotVerified:
      "The package is ready but not verified: no SHA-256 published by its project is known for this file.",
    releaseShaUnknown: "Unknown. The file cannot be verified.",
    releaseSha: "SHA-256",
    releaseSize: "Size",
    releaseNotesTitle: "Release Notes",
    noReleaseNotes: "No release notes provided.",
    openOnGithub: "Open on GitHub",
    openWebsite: "Open website",
    repoLinksTitle: "Developer repositories",

    // Step 4: Install / Uninstall / Reboot
    step4Title: "4. Install / Uninstall & Reboot",
    untestedRiskCheck:
      "I understand this beta installation modifies the head unit and I accept the risk.",
    installBtn: "Install Package",
    installing: "Installing...",
    uninstallBtn: "Uninstall Package",
    uninstalling: "Uninstalling...",
    rebootBtn: "Reboot Head Unit",
    rebooting: "Restarting...",
    rebootHint:
      "The head unit is never rebooted automatically. Trigger a reboot manually when you are ready.",
    prepareNbtUsbBtn: "Prepare NBT USB Stick",
    preparingUsb: "Preparing USB stick...",
    probeRequiredHint: "Complete the compatibility check in Step 2 before installing.",
    releaseRequiredHint: "Select a release in Step 3 to continue.",
    riskCheckRequiredHint: "Tick the risk acknowledgement checkbox above to continue.",
    busyElsewhereHint: "An installation or removal is running on the page of another head unit. Wait until it ends.",

    // Check
    checkTitle: "Something wrong? Check",
    checkHint:
      "The app only reads and changes nothing on the head unit. It shows what works, what does not and what to do. Wait at least 2 minutes after iDrive has started.",
    checkBtn: "Check",
    checking: "Checking...",
    checkStateOk: "OK",
    checkStateProblem: "Problem",
    checkStateUnknown: "Not known",
    checkStateNote: "Info",

    // BMW online services
    onlineFixTitle: "Bring the BMW online services back",
    onlineFixHint:
      "The SSH unlock file switches off the packet filter that BMW's online connection needs. The app moves the start entry of that file aside under the name srm.cfg.off and deletes nothing. Port 31 is closed after that. So this works only over port 22: make SSH permanent first and choose port 22 above.",
    onlineFixConfirm: "SSH answers on port 22. I know that port 31 will be closed.",
    onlineFixBtn: "Bring the Online Services Back",
    onlineUndoTitle: "Undo the fix for the online services",
    onlineUndoHint:
      "The start entry of the SSH unlock file is set aside as srm.cfg.off. If you undo that, SSH answers on port 31 again too, but the BMW online services stop again.",
    onlineUndoConfirm: "I know that the BMW online services will stop again.",
    onlineUndoBtn: "Undo",
    onlineRunning: "Changing...",

    // Emergency USB stick
    offStickTitle: "iDrive keeps restarting?",
    offStickHint:
      "While an emergency USB stick is in the car, CarPlay / Android Auto stays off, so that you can remove the package or install it again. The stick needs no SSH.",
    offStickOpenBtn: "Emergency USB Stick...",
    offStickWrites:
      "The app adds an empty file named disable_aacp.txt. It deletes and changes nothing else on the stick.",
    offStickBtn: "Make the Emergency USB Stick",

    // Logs of the head unit
    unitLogsTitle: "Something wrong? Save the logs",
    unitLogsHint:
      "The app saves the logs of the head unit as a zip file on this computer. It sends them to nobody and changes nothing on the head unit. It removes the personal data that it knows (VIN, phone names, numbers, addresses, passwords). Still look through the zip file before you share it.",
    unitLogsHintEvo:
      "Android Auto has no logs here while \"Save logs to USB\" or \"Disable logging\" is ticked.",
    unitLogsHintId4: "Save the logs before you restart the head unit. SSH may close with a restart.",
    unitLogsHintEntrynav2: "Android Auto keeps logs only while \"Keep logs\" is ticked in its menu.",
    unitLogsBtn: "Save Head Unit Logs",
    unitLogsSaving: "Reading the logs...",
    unitLogsLook: "Look through the zip file before you share it.",
    unitLogsMissing: "Not in the zip file:",

    // USB Picker
    usbTitle: "USB Drive Selection",
    usbRefreshBtn: "Refresh USB Drives",
    usbScanning: "Scanning USB drives...",
    usbEmpty: "No removable USB drives found. Insert a FAT32-formatted USB drive and refresh.",
    usbEjectBtn: "Safe Eject",
    usbEjecting: "Ejecting...",
    usbFat32Warn: "Selected drive is not FAT32. The head unit can only read FAT32-formatted USB drives.",

    // CIC View
    cicTitle: "CIC HIGH (USB Installation)",
    cicDesc: "Prepare a FAT32 USB stick to install Android Auto (AAPlugin) or Apple CarPlay (CPPlugin) on CIC HIGH.",
    cicStep1Title: "1. Package & Release Selection",
    cicStep2Title: "2. Certificate & Key Files",
    cicCertAaNote:
      "For AAPlugin, bundled third-party certificates are never copied. You must select your own certificate and key files to install.",
    cicCertCpNote:
      "For CPPlugin (Apple CarPlay), you must provide your own MFi certificate and private key files. If CarPlay is already installed in this car, choose the update in step 3: then no files are needed.",
    cicUpdateNote:
      "An update needs no files. The certificate files and your settings in the car (steering side, name, buttons) stay as they are. Choose this only if CarPlay is already installed in this car.",
    certPathLabel: "Certificate File",
    keyPathLabel: "Private Key File",
    browseBtn: "Browse...",
    clearBtn: "Clear",
    notSelected: "Not selected",
    cicStep3Title: "3. Prepare USB Stick",
    cicModeLabel: "Operation Mode",
    cicModeInstall: "Prepare Install USB",
    cicModeUpdate: "Prepare Update USB (CarPlay is already installed)",
    cicModeUninstall: "Prepare Uninstall USB",
    prepareCicUsbBtn: "Prepare CIC USB Stick",
    cicStep4Title: "4. Read Logs After Returning From Car",
    cicReadLogsDesc:
      "After running the USB stick in the vehicle, plug it back into your computer and read the CIC logs.",
    cicReadLogsBtn: "Read Logs From USB",
    readingCicLogs: "Reading USB logs...",
    cicLogsPrivacyNote:
      "The logs can contain the VIN, MAC addresses and phone names. Check them before sharing.",

    // Extra Apps View
    extraTitle: "Extra Apps (Made by Others)",
    extraDesc:
      "These programs do not belong to this app. Other people make them. This app only downloads the official installer, checks it and opens it.",
    deckWhat:
      "Adds more menus under My Vehicle: gauges, acceleration timing, engine fault codes, engine tune settings and colors. It does not install CarPlay or Android Auto.",
    deckUnits:
      "Only for NBT EVO with iDrive 6 and for EntryNav2. Not for iDrive 4, NBT or CIC. The project does not mention iDrive 5.",
    deckWarnTitle: "Read this first",
    deckWarnOthers:
      "Other people make it. The license depends on the part: the project's own parts up to version 0.8.1 are under the MIT License, and CarPlayDeck is for noncommercial use only. Of parts added later you may only use the official version for yourself. Take questions and bugs to that project.",
    deckWarnUnit:
      "It changes the software of your head unit. Version 0.8.0 made some NBT EVO units restart again and again and was withdrawn. When version 0.8.1 came out, the author wrote that its changes had not been tested in a car yet.",
    deckWarnDriving:
      "Engine tune, drive mode and light functions change how the car behaves. Use them only when the car is parked, and at your own risk.",
    deckWarnCarPlay:
      "If you installed CarPlay or Android Auto with this app, leave CarPlayDeck unticked. On NBT EVO it uses the same files as CarPlay Advanced: one replaces the other, and removing one also removes the other. \"Select all\" there ticks it too.",
    deckWarnTogether:
      "Do not use both programs at the same time. While the installer is open, this app does not install or remove anything, restart the head unit or save its logs. Checking which head unit is connected still works, because that only reads. This app cannot see an installer that you started by hand.",
    deckWarnLost:
      "If the installer shows an error or loses the connection, keep the ignition on and wait 5 minutes. What it started may still be running on the head unit, or be undone there.",
    deckWarnRemove:
      "Removing a package in this app does not remove iDriveDeck. Use iDriveDeck's own installer for that.",
    deckStepsTitle: "How to do it",
    deckStep1:
      "Put the car in P, switch the ignition on and plug in the ENET cable. On NBT EVO, open SSH in the car first (Open SSH page). The Bavarian SSH Client needs internet for that: connect the computer to your phone's hotspot. On EntryNav2 you need the SSH password of the head unit.",
    deckStep2:
      "Press the button below. This needs internet unless the installer is still open. Your phone's hotspot is enough. You can also open the installer at home and leave it open.",
    deckStep3:
      "The page of the installer opens in your browser. It is in English. On Windows an empty black window can open too: do not close it.",
    deckStep4: "On that page, use \"Check compatibility\" first. Then choose the menus you want.",
    deckStep5:
      "When you are done, press \"Quit\" on that page. Closing the tab does not close the program. If you closed the tab by mistake, press the button below again.",
    deckConfirm:
      "I have read this. I know that other people make this program, that it changes the head unit, and that the risk is mine.",
    deckOpenBtn: "Download, check and open",
    deckOpening: "Downloading and checking...",
    deckLost:
      "This app did not see the installer end with Quit. What it started may still be running on the head unit. Keep the ignition on and wait 5 minutes.",
    deckChecked:
      "The file comes only from the project's GitHub page. It is not opened if its SHA-256 differs from the one on GitHub, or if GitHub gives none. This only shows that it is the file on GitHub, not that it is safe.",
    deckLinux:
      "iDriveDeck has no installer for Linux. Here you can only open the project's page. You need a macOS or Windows computer to install it.",
    deckProjectBtn: "Project page",
    deckReleasesBtn: "Open the release page",
    deckRecoveryBtn: "Recovery tool for 0.8.0",
    deckRecoveryHint:
      "If your head unit restarts again and again since version 0.8.0, use the project's recovery tool first. It is on the page of version 0.7.22: iDriveDeck-Recovery. The author writes there that it has not been tested in a car yet.",
    deckCardDesc:
      "A separate program that adds gauges, fault codes and other menus. It does not belong to this app.",
    deckCardBtn: "Open the Extra Apps page",
    // SSH Open View
    sshOpenTitle: "Open SSH Access",
    sshOpenDesc: "Tools to enable SSH access on NBT and NBT EVO head units.",
    sshNbtCardTitle: "NBT (iDrive 4) — Enable SSH via USB",
    sshNbtCardDesc:
      "Select your own NBT_SSH.BIN file generated with HU Tool and write it to a FAT32 USB drive. This app does not bundle NBT_SSH.BIN.",
    sshNbtValinetNote:
      "Note: valinet/nbt-aacp supports direct USB installation without enabling SSH.",
    nbtBinLabel: "Local NBT_SSH.BIN File",
    writeNbtSshBtn: "Write NBT_SSH.BIN to USB",
    writingUsb: "Writing to USB...",
    permanentTitle: "Make SSH permanent",
    permanentHint:
      "The stick opens SSH on port 31 only. This step stores a setting on the head unit (SYS_DEBUG = 1). After the car has slept, SSH should answer on port 22. SSH as root then stays open on the ENET side with the same password, and a BMW diagnosis may list a fault about it. The app cannot undo this setting. Only for the original NBT. Press it after the stick has opened SSH, with the stick and the ENET cable still in.",
    permanentBtn: "Make SSH Permanent",
    permanentRunning: "Working... Keep the ignition on",

    sshEvoCardTitle: "NBT EVO — SSH Unlock Options",
    sshEvoOptATitle: "Option A: Bavarian SSH Client (Temporary)",
    sshEvoOptADesc:
      "Opens temporary SSH access until reboot. Its developer says that nothing is stored on the unit. Not confirmed on iDrive 4. Verified via SHA-256 for Windows, macOS, and Linux.",
    launchBavarianBtn: "Launch Bavarian SSH Client",
    launching: "Launching...",

    sshEvoOptBTitle: "Option B: NBT-Evo SSH Unlocker — Xayanix (Permanent, with a risk)",
    sshEvoOptBDesc:
      "Writes to the head unit to open SSH permanently or to close it again. Some owners had a black screen and no sound after a failed attempt, also on 007.xxx software. The app opens this tool only on 007.xxx software (iDrive 5/6), but that is no guarantee. It cannot be used on iDrive 4. Press Test first and go on only if Test finds the head unit in its normal state. Close its window when it has finished: no installation or removal starts while it is open.",
    sshEvoOptBBlackTitle: "If the screen is black or there is no sound after using this tool",
    sshEvoOptBBlackBody:
      "Do not press Unlock SSH or Restore factory again: both write to the head unit. Keep the battery on a charger and the ENET cable connected. In the tool press Detect, then Test. If Test shows an active fault 026300 or energy=03, press Exit transport mode and type EXIT. The head unit may restart. The tool's developer has not confirmed this button on a real unit yet. If it does not help, stop and have \"Delete transport mode\" done with BMW ISTA.",
    gatewayIpLabel: "Gateway IP Address (Optional)",
    gatewayIpPlaceholder: "Leave empty for auto-discovery (e.g. 169.254.199.99)",
    launchXayanixBtn: "Launch Xayanix EVO SSH Unlocker",

    // Logs View
    logsTitle: "Session Logs",
    logsDesc:
      "All network, USB, SSH, and package verification logs for this session. Saving removes the personal data that the app knows. Still look through the file before you share it.",
    logsFilterAll: "All",
    logsSearchPlaceholder: "Search logs...",
    logsClearBtn: "Clear",
    logsSaveBtn: "Save Logs",
    logsEmpty: "No log entries to display.",
    logsSavedMsg: "Logs saved to:",
    logsShowMoreBtn: "Show more",

    // About View
    aboutTitle: "About",
    aboutDesc: "Cross-platform head unit package installer and diagnostic utility.",
    aboutInfoTitle: "Application Info",
    aboutVersion: "Version",
    aboutPlatform: "Platform",
    aboutRepo: "Repository",
    aboutLogFile: "Log File",
    aboutCacheDir: "Cache Directory",
    aboutOpenRepo: "Open GitHub Repository",

    updaterTitle: "Application Updates",
    updaterDesc: "Check for new releases of koraykarcan/idrive-installer.",
    updaterCheckBtn: "Check for Updates",
    updaterChecking: "Checking for updates...",
    updaterUpToDate: "Application is up to date.",
    updaterAvailable: "New version available:",
    updaterDownloadInstallBtn: "Download & Install",
    updaterInstalling: "Downloading and installing update...",
    updaterRelaunchBtn: "Restart Application",
    updaterReadyRelaunch: "Update installed. Restart the application to apply changes.",
    updaterRelaunchFailed: "The app could not restart. Close it and open it again.",
    updaterUnavailable: "Could not check for updates (you may be offline or running an unsigned dev build).",

    creditsTitle: "Third-Party Credits & Notices",
    creditsIntro:
      "This utility builds upon the work of the projects and community contributors below. Each package remains subject to its own license and is downloaded directly from its repository.",
    disclaimerText:
      "This is an independent open-source tool and is not affiliated with, endorsed by, or sponsored by BMW AG, MINI, or Apple Inc.",
  },

  de: {
    appTitle: "iDrive Installer",
    appSubtitle: "Installationshilfe für die Headunit",
    langLabel: "Sprache",
    themeLight: "Helles Design",
    themeDark: "Dunkles Design",
    themeToggleAria: "Farbschema umschalten",

    // Sidebar
    navUnits: "Headunits",
    navTools: "Werkzeuge & System",
    navEntrynav2: "EntryNav2",
    navNbt: "NBT",
    navNbtevo: "NBT EVO",
    navNbtevoId4: "NBT EVO iDrive 4",
    navCic: "CIC HIGH",
    navSshOpen: "SSH öffnen",
    navExtraApps: "Zusatz-Apps",
    navLogs: "Protokolle",
    navAbout: "Über",

    // How to install
    navGuide: "So installierst du",
    guideTitle: "So installierst du",
    guideDesc: "Fang hier an, wenn du zum ersten Mal installierst. Diese Seite öffnet sich auch ohne Internet.",
    guideLink: "Zum ersten Mal? Schritt-für-Schritt-Anleitung",
    guideFirstTitle: "Zum ersten Mal?",
    guideFirstBody: "In der Anleitung steht, was du brauchst und wann du welchen Schritt machst.",
    guideOpen: "Anleitung öffnen",
    guidePickUnit: "Wähle deine Headunit",
    guideWarningTitle: "Lies das, bevor du anfängst",
    guideNeed: "Was du brauchst",
    guideProblems: "Wenn etwas schiefgeht",
    guideLinksHint: "Die eigenen Seiten der Projekte (Englisch, Internet nötig):",
    guideGlossary: "Was bedeuten diese Wörter?",

    // Unit finder
    navAria: "Navigation",
    navIdentify: "Meine Headunit finden",
    identifyTitle: "Welche Headunit habe ich?",
    identifyDesc:
      "Jedes Paket passt nur zu einer Headunit. Wenn du deine nicht kennst, nutze einen der Wege unten.",
    identifyNotSure: "Nicht sicher, welche Headunit du hast?",
    identifyMapTitle: "Über den Kartennamen finden (kein Kabel nötig)",
    identifyMapSubtitle: "Jede Headunit nutzt ihre eigene Karte, deshalb verrät der Kartenname die Headunit.",
    identifyMapStep1: "Drück im Auto MENU und öffne Navigation.",
    identifyMapStep2:
      "Drück OPTION und wähle am Ende der Liste \"Navigationssystem-Version\". Bei manchen Autos liegt das unter Einstellungen > Position und Version.",
    identifyMapStep3: "Wähle unten das Wort aus dem Kartennamen, oder tippe, was auf dem Bildschirm steht.",
    identifyTextLabel: "Was der Bildschirm zeigt",
    identifyTextPlaceholder: "Beispiel: Road Map EUROPE Next 2022-1 oder NBT_O16255A",
    identifyYourUnit: "Deine Headunit:",
    identifyOpenPage: "Seite {unit} öffnen",
    identifyMapHint:
      "Vor der Installation verbindet sich die App mit der Headunit und prüft das noch einmal. Passt es nicht, wird nichts geschrieben.",
    identifyEvoHint: "NBT EVO hat zwei Seiten: eine für iDrive 5 und 6 und eine für iDrive 4. iDrive 4 steckt vor allem in Autos von 2015 und 2016 und hat ein eigenes Paket. Wenn du unsicher bist, prüf mit dem ENET-Kabel; die App stoppt, wenn es nicht passt.",
    identifyCicHint:
      "CIC HIGH wird vom USB-Stick installiert. Der Installer im Auto prüft zusätzlich deine Softwareversion.",
    identifyUnsupportedTitle: "Diese Headunit wird nicht unterstützt",
    identifyUnsupportedEntrynav:
      "Das ist die erste Generation EntryNav. Der Name ähnelt EntryNav2, es ist aber eine andere Headunit; EntryNav2-Pakete laufen darauf nicht.",
    identifyUnsupportedChamp2: "Das ist CHAMP2 (Business-Navigation). Diese App hat kein Paket dafür.",
    identifyUnsupportedCcc: "Das ist CCC. Diese App hat kein Paket dafür.",
    identifyUnsupportedMgu: "Das ist MGU (iDrive 7 oder neuer). Diese App hat kein Paket dafür.",
    identifyAmbiguous:
      "Dieser Text passt zu mehr als einer Headunit. Tippe nur den Kartennamen, oder nutze den Kabelweg unten.",
    identifyNoMatch:
      "Aus diesem Text geht die Headunit nicht hervor. Tippe den Kartennamen genau so, wie er angezeigt wird. ID5 oder ID6 reicht nicht, weil NBT EVO und EntryNav2 dieselben Menüs nutzen.",
    identifyCableTitle: "Per Kabel finden (am sichersten)",
    identifyCableSubtitle:
      "Steck das ENET-Kabel an und schalte die Zündung ein. Die App fragt die Headunit, was sie ist, und ändert nichts. SSH muss auf der Headunit offen sein. CIC HIGH lässt sich so nicht finden.",
    identifyScanBtn: "Suchen und erkennen",
    identifying: "Headunit wird erkannt...",
    identifyHostLabel: "IP-Adresse (optional)",
    identifyHostPlaceholder: "Wird beim Suchen gefunden",
    identifyManualBtn: "Erkennen",
    identifyPickOne: "Mehr als ein Gerät wurde gefunden. Wähle deine Headunit:",
    identifyUseMapName: "Du kannst die Headunit auch oben über den Kartennamen finden.",
    connNoAdapter:
      "Auf diesem Computer wurde keine Kabelverbindung zum Auto gefunden. Steck beide Enden des ENET-Kabels ein, schalte die Zündung ein, warte eine Minute und such erneut. Ändert sich nichts, probier ein anderes Kabel oder einen USB-Netzwerkadapter.",
    connNoAnswer:
      "Dieser Computer hat eine Verbindung, die zum Kabel passt, aber das Auto hat nicht geantwortet. Schalte die Zündung ein, prüf beide Enden des ENET-Kabels und schalte ein VPN aus. Warte eine Minute und such erneut.",
    connGatewayOnly:
      "Das Auto hat geantwortet, Kabel und Zündung sind also in Ordnung. Die Headunit hat aber nicht geantwortet. Warte, bis iDrive vollständig gestartet ist, und such erneut. Hilft das nicht, ist SSH auf der Headunit vielleicht zu, oder die Headunit hat eine andere Adresse.",
    connSshClosed:
      "Ein Gerät hat geantwortet, aber SSH ist dort zu. Das kann deine Headunit oder ein anderes Gerät im Netz sein. Wenn iDrive gerade erst gestartet ist, warte 2 Minuten und such erneut. Für NBT und NBT EVO sieh auf der Seite \"SSH öffnen\" nach. Diese App kann SSH auf EntryNav2 nicht öffnen: lass es von jemandem öffnen, der BMWs codiert.",
    portSsh: "SSH antwortet",
    portNotSsh: "offen, aber kein SSH",
    portRefused: "geschlossen",
    portNoAnswer: "keine Antwort",
    identifyConfirmed: "Direkt von der Headunit gelesen:",
    identifyUnknownSystem: "Verbunden, aber das ist keine unterstützte Headunit:",
    identifyNoNavTitle: "Keine Navigation im Auto?",
    identifyNoNavBody:
      "Schau auf einer VIN-Decoder-Seite nach den Ausstattungscodes deines Autos. Sie grenzen es ein; nimm den Kabelweg, um sicher zu sein.",
    identifyCode609: "609 (Navigation Professional): CIC HIGH, NBT oder NBT EVO",
    identifyCode606: "606 (Navigation Business): meist EntryNav oder EntryNav2",
    identifyCode6u3: "6U3 (Live Cockpit Professional): MGU, nicht unterstützt",
    logsLevelAria: "Filter für die Protokollstufe",

    // Badges
    badgeBeta: "Beta",
    badgeCached: "Offline gespeichert",
    badgeNotVerified: "Nicht geprüft",
    badgeStable: "Stabil",
    badgePrerelease: "Vorabversion",
    badgeRecommended: "Empfohlen",
    badgeMatch: "Kompatibel",
    badgeMismatch: "Passt nicht — Installation gesperrt",
    badgeFat32: "FAT32",
    badgeNotFat32: "Kein FAT32",

    // Safety banner
    safetyTitle: "Sicherheitscheck am Fahrzeug",
    safetyBody:
      "Bevor du weitermachst: Auto in P, Zündung an, Batterie ausreichend geladen und ENET-/USB-Kabel fest gesteckt. Schalte die Zündung während der Installation nicht aus.",

    // Unit View headers
    unitEntrynav2Title: "EntryNav2 (iDrive 6 Entry)",
    unitEntrynav2Desc: "Apple CarPlay oder Android Auto per SSH installieren.",
    unitNbtTitle: "NBT (iDrive 4)",
    unitNbtDesc: "CarPlay & Android Auto per SSH oder USB-Stick installieren.",
    unitNbtevoTitle: "NBT EVO (iDrive 5 / 6)",
    unitNbtevoDesc: "CarPlay Advanced Settings oder NBT-AAD per SSH installieren.",
    unitNbtevoId4Title: "NBT EVO (iDrive 4)",
    unitNbtevoId4Desc: "Apple CarPlay und Android Auto per SSH installieren. Die Pakete für iDrive 5 und 6 passen nicht zu dieser Headunit.",

    // Step 1: Discover & Connect
    step1Title: "1. Headunit finden & verbinden",
    discoverBtn: "Headunit automatisch finden",
    discovering: "Netzwerk wird durchsucht...",
    discoveredEmpty: "Noch keine Headunit gefunden. Steck das ENET-Kabel an und such erneut, oder gib die IP von Hand ein.",
    discoveredCount: "Gerät(e) haben mit SSH geantwortet",
    useCandidate: "Auswählen",
    hostLabel: "IP-Adresse der Headunit",
    portLabel: "SSH-Port",
    userLabel: "Benutzername",
    passwordLabel: "SSH-Passwort",
    passwordPlaceholder: "Passwort (wird nie gespeichert oder protokolliert)",
    passwordHintEvo: "Auf entsperrten NBT-EVO-Headunits kann das Passwort leer bleiben. Es wird nie gespeichert oder protokolliert.",
    passwordHintDefault: "Das Passwort bleibt nur für diesen Vorgang im Speicher; es wird nie auf die Festplatte oder ins Protokoll geschrieben.",
    hostKeyLabel: "Erwarteter SSH-Hostschlüssel-Fingerabdruck (TOFU)",
    hostKeyPlaceholder: "Wird beim ersten Prüfen automatisch ausgefüllt",
    hostKeyClear: "Leeren",
    tofuWarningTitle: "SSH-Hostschlüssel geändert oder ungeprüft",
    tofuAcceptBtn: "Neuen Hostschlüssel akzeptieren & weiter",

    // Step 2: Probe
    step2Title: "2. Kompatibilitätsprüfung",
    probeBtn: "Headunit prüfen",
    probing: "Headunit wird geprüft...",
    probeNotRun: "Führ vor der Installation eine reine Leseprüfung der Kompatibilität durch.",
    probeDetected: "Erkannte Headunit",
    probeOs: "Betriebssystem",
    probeArch: "Architektur",
    probeHostKey: "SSH-Fingerabdruck",
    probeFreeSpace: "Freier Speicher",
    probeExisting: "Vorhandene Installation",
    probeNone: "Nichts erkannt",
    probeUnknown: "Unbekannt",
    probeMismatchBlock:
      "Die erkannte Headunit passt nicht zum gewählten Tab. Die Installation ist gesperrt, um die Headunit zu schützen.",

    // Step 3: Package & Release
    step3Title: "3. Paket & Version wählen",
    featureChoiceLabel: "Was möchtest du installieren?",
    featureBothHint: "Dieses Paket installiert CarPlay und Android Auto zusammen.",
    transportLabel: "Installationsweg",
    transportSsh: "SSH (ENET-Kabel)",
    transportUsb: "USB-Stick (kein SSH nötig)",
    channelsLabel: "Versionskanäle",
    channelStable: "Stabil",
    channelBeta: "Beta",
    channelPrerelease: "Vorabversion",
    refreshReleasesBtn: "Versionen aktualisieren",
    loadingReleases: "Versionen werden geladen...",
    noReleasesFound: "Für die gewählten Kanäle wurde keine passende Version gefunden.",
    offlineNotice: "Keine Internetverbindung — es werden nur lokal gespeicherte Offline-Versionen gezeigt.",
    preDownloadBtn: "Vorab herunterladen (für Offline-Nutzung)",
    downloading: "Wird heruntergeladen...",
    downloadedOk: "Paket heruntergeladen und SHA-256 geprüft.",
    downloadedNotVerified:
      "Das Paket ist bereit, aber nicht geprüft: für diese Datei ist kein vom Projekt veröffentlichtes SHA-256 bekannt.",
    releaseShaUnknown: "Unbekannt. Die Datei kann nicht geprüft werden.",
    releaseSha: "SHA-256",
    releaseSize: "Größe",
    releaseNotesTitle: "Versionshinweise",
    noReleaseNotes: "Keine Versionshinweise vorhanden.",
    openOnGithub: "Auf GitHub öffnen",
    openWebsite: "Website öffnen",
    repoLinksTitle: "Entwickler-Repositories",

    // Step 4: Install / Uninstall / Reboot
    step4Title: "4. Installieren / Entfernen & Neustart",
    untestedRiskCheck:
      "Ich verstehe, dass diese Beta-Installation die Headunit verändert, und ich übernehme das Risiko.",
    installBtn: "Paket installieren",
    installing: "Wird installiert...",
    uninstallBtn: "Paket entfernen",
    uninstalling: "Wird entfernt...",
    rebootBtn: "Headunit neu starten",
    rebooting: "Wird neu gestartet...",
    rebootHint:
      "Die Headunit wird nie automatisch neu gestartet. Starte sie von Hand neu, wenn du bereit bist.",
    prepareNbtUsbBtn: "NBT-USB-Stick vorbereiten",
    preparingUsb: "USB-Stick wird vorbereitet...",
    probeRequiredHint: "Schließ vor der Installation die Kompatibilitätsprüfung in Schritt 2 ab.",
    releaseRequiredHint: "Wähle in Schritt 3 eine Version, um weiterzumachen.",
    riskCheckRequiredHint: "Setz das Häkchen zur Risiko-Bestätigung oben, um weiterzumachen.",
    busyElsewhereHint: "Auf der Seite einer anderen Headunit läuft eine Installation oder Entfernung. Warte, bis sie fertig ist.",

    // Check
    checkTitle: "Stimmt etwas nicht? Prüfen",
    checkHint:
      "Die App liest nur und ändert nichts an der Headunit. Sie zeigt, was geht, was nicht und was du tun sollst. Warte nach dem Start von iDrive mindestens 2 Minuten.",
    checkBtn: "Prüfen",
    checking: "Wird geprüft...",
    checkStateOk: "OK",
    checkStateProblem: "Problem",
    checkStateUnknown: "Unbekannt",
    checkStateNote: "Info",

    // BMW online services
    onlineFixTitle: "BMW-Onlinedienste wiederherstellen",
    onlineFixHint:
      "Die SSH-Freischaltdatei schaltet den Paketfilter aus, den BMWs Onlineverbindung braucht. Die App legt den Starteintrag dieser Datei unter dem Namen srm.cfg.off beiseite und löscht nichts. Danach ist Port 31 zu. Deshalb geht das nur über Port 22: mach SSH zuerst dauerhaft und wähle oben Port 22.",
    onlineFixConfirm: "SSH antwortet auf Port 22. Ich weiß, dass Port 31 danach zu ist.",
    onlineFixBtn: "Onlinedienste wiederherstellen",
    onlineUndoTitle: "Die Korrektur der Onlinedienste rückgängig machen",
    onlineUndoHint:
      "Der Starteintrag der SSH-Freischaltdatei liegt als srm.cfg.off beiseite. Machst du das rückgängig, antwortet SSH wieder auch auf Port 31, aber die BMW-Onlinedienste funktionieren dann wieder nicht mehr.",
    onlineUndoConfirm: "Ich weiß, dass die BMW-Onlinedienste dann wieder nicht mehr funktionieren.",
    onlineUndoBtn: "Rückgängig",
    onlineRunning: "Wird geändert...",

    // Emergency USB stick
    offStickTitle: "iDrive startet immer wieder neu?",
    offStickHint:
      "Solange ein Notfall-USB-Stick im Auto steckt, bleibt CarPlay / Android Auto aus, damit du das Paket entfernen oder neu installieren kannst. Der Stick braucht kein SSH.",
    offStickOpenBtn: "Notfall-USB-Stick...",
    offStickWrites:
      "Die App legt eine leere Datei namens disable_aacp.txt an. Sie löscht und ändert sonst nichts auf dem Stick.",
    offStickBtn: "Notfall-USB-Stick erstellen",

    // Logs of the head unit
    unitLogsTitle: "Stimmt etwas nicht? Protokolle speichern",
    unitLogsHint:
      "Die App speichert die Protokolle der Headunit als Zip-Datei auf diesem Computer. Sie schickt sie niemandem und ändert nichts an der Headunit. Persönliche Daten, die sie kennt, entfernt sie (VIN, Telefonnamen, Nummern, Adressen, Passwörter). Schau die Zip-Datei trotzdem durch, bevor du sie teilst.",
    unitLogsHintEvo:
      "Android Auto hat hier keine Protokolle, solange \"Save logs to USB\" oder \"Disable logging\" angehakt ist.",
    unitLogsHintId4:
      "Speichere die Protokolle, bevor du die Headunit neu startest. Mit einem Neustart kann SSH zugehen.",
    unitLogsHintEntrynav2:
      "Android Auto führt nur Protokoll, solange in seinem Menü \"Keep logs\" angehakt ist.",
    unitLogsBtn: "Protokolle der Headunit speichern",
    unitLogsSaving: "Protokolle werden gelesen...",
    unitLogsLook: "Schau die Zip-Datei durch, bevor du sie teilst.",
    unitLogsMissing: "Nicht in der Zip-Datei:",

    // USB Picker
    usbTitle: "USB-Laufwerk wählen",
    usbRefreshBtn: "USB-Laufwerke aktualisieren",
    usbScanning: "USB-Laufwerke werden gesucht...",
    usbEmpty: "Kein wechselbares USB-Laufwerk gefunden. Steck einen FAT32-formatierten USB-Stick ein und aktualisiere.",
    usbEjectBtn: "Sicher auswerfen",
    usbEjecting: "Wird ausgeworfen...",
    usbFat32Warn: "Das gewählte Laufwerk ist kein FAT32. Die Headunit kann nur FAT32-formatierte USB-Sticks lesen.",

    // CIC View
    cicTitle: "CIC HIGH (USB-Installation)",
    cicDesc: "Einen FAT32-USB-Stick vorbereiten, um Android Auto (AAPlugin) oder Apple CarPlay (CPPlugin) auf CIC HIGH zu installieren.",
    cicStep1Title: "1. Paket & Version wählen",
    cicStep2Title: "2. Zertifikat- & Schlüsseldateien",
    cicCertAaNote:
      "Für AAPlugin werden mitgelieferte Zertifikate Dritter nie kopiert. Du musst deine eigenen Zertifikat- und Schlüsseldateien wählen, um zu installieren.",
    cicCertCpNote:
      "Für CPPlugin (Apple CarPlay) musst du dein eigenes MFi-Zertifikat und den privaten Schlüssel angeben. Ist CarPlay in diesem Auto schon installiert, wähle in Schritt 3 das Update: dann brauchst du keine Dateien.",
    cicUpdateNote:
      "Ein Update braucht keine Dateien. Die Zertifikatdateien und deine Einstellungen im Auto (Lenkseite, Name, Tasten) bleiben, wie sie sind. Wähle das nur, wenn CarPlay in diesem Auto schon installiert ist.",
    certPathLabel: "Zertifikatdatei",
    keyPathLabel: "Datei mit privatem Schlüssel",
    browseBtn: "Durchsuchen...",
    clearBtn: "Leeren",
    notSelected: "Nicht gewählt",
    cicStep3Title: "3. USB-Stick vorbereiten",
    cicModeLabel: "Vorgang",
    cicModeInstall: "Installations-USB vorbereiten",
    cicModeUpdate: "Update-USB vorbereiten (CarPlay ist schon installiert)",
    cicModeUninstall: "Deinstallations-USB vorbereiten",
    prepareCicUsbBtn: "CIC-USB-Stick vorbereiten",
    cicStep4Title: "4. Protokolle lesen, wenn du vom Auto zurück bist",
    cicReadLogsDesc:
      "Nachdem der USB-Stick im Auto gelaufen ist, steck ihn wieder an den Computer und lies die CIC-Protokolle.",
    cicReadLogsBtn: "Protokolle vom USB lesen",
    readingCicLogs: "USB-Protokolle werden gelesen...",
    cicLogsPrivacyNote:
      "Die Protokolle können die VIN, MAC-Adressen und Telefonnamen enthalten. Prüf sie, bevor du sie teilst.",

    // Extra Apps View
    extraTitle: "Zusatz-Apps (von anderen)",
    extraDesc:
      "Diese Programme gehören nicht zu dieser App. Andere machen sie. Diese App lädt nur das offizielle Installationsprogramm herunter, prüft es und öffnet es.",
    deckWhat:
      "Fügt unter My Vehicle weitere Menüs hinzu: Anzeigen, Beschleunigungsmessung, Motor-Fehlercodes, Tuning-Einstellungen und Farben. Es installiert weder CarPlay noch Android Auto.",
    deckUnits:
      "Nur für NBT EVO mit iDrive 6 und für EntryNav2. Nicht für iDrive 4, NBT oder CIC. iDrive 5 nennt das Projekt nicht.",
    deckWarnTitle: "Lies das zuerst",
    deckWarnOthers:
      "Andere machen das Programm. Die Lizenz hängt vom Teil ab: die eigenen Teile des Projekts bis Version 0.8.1 stehen unter der MIT-Lizenz, CarPlayDeck ist nur für nicht kommerzielle Nutzung. Bei später hinzugefügten Teilen darfst du die offizielle Version nur privat nutzen. Fragen und Fehler gehören zu jenem Projekt.",
    deckWarnUnit:
      "Es ändert die Software deiner Headunit. Version 0.8.0 ließ manche NBT EVO immer wieder neu starten und wurde zurückgezogen. Als Version 0.8.1 erschien, schrieb der Autor, dass ihre Änderungen noch nicht im Auto getestet waren.",
    deckWarnDriving:
      "Tuning, Antriebsmodus und Lichtfunktionen ändern, wie sich das Auto verhält. Nutze sie nur, wenn das Auto geparkt ist, und auf eigenes Risiko.",
    deckWarnCarPlay:
      "Hast du CarPlay oder Android Auto mit dieser App installiert, hake CarPlayDeck nicht an. Auf NBT EVO nutzt es dieselben Dateien wie CarPlay Advanced: eines ersetzt das andere, und wer eines entfernt, entfernt auch das andere. \"Select all\" hakt es dort mit an.",
    deckWarnTogether:
      "Nutze nicht beide Programme gleichzeitig. Solange das Installationsprogramm offen ist, installiert und entfernt diese App nichts, startet die Headunit nicht neu und speichert ihre Protokolle nicht. Zu prüfen, welche Headunit verbunden ist, geht weiter, denn das liest nur. Ein Installationsprogramm, das du von Hand gestartet hast, sieht diese App nicht.",
    deckWarnLost:
      "Zeigt das Installationsprogramm einen Fehler oder verliert es die Verbindung, lass die Zündung an und warte 5 Minuten. Was es gestartet hat, kann auf der Headunit noch laufen oder gerade rückgängig gemacht werden.",
    deckWarnRemove:
      "Das Entfernen in dieser App entfernt iDriveDeck nicht. Nimm dafür das Installationsprogramm von iDriveDeck.",
    deckStepsTitle: "So geht es",
    deckStep1:
      "Stell das Auto auf P, schalte die Zündung ein und steck das ENET-Kabel an. Auf NBT EVO öffne zuerst im Auto SSH (Seite SSH öffnen). Der Bavarian SSH Client braucht dafür Internet: verbinde den Computer mit dem Hotspot deines Telefons. Auf EntryNav2 brauchst du das SSH-Passwort der Headunit.",
    deckStep2:
      "Drück den Knopf unten. Dafür brauchst du Internet, außer das Installationsprogramm ist noch offen. Der Hotspot deines Telefons reicht. Du kannst es auch zu Hause öffnen und offen lassen.",
    deckStep3:
      "Die Seite des Installationsprogramms öffnet sich in deinem Browser. Sie ist auf Englisch. Unter Windows kann sich auch ein leeres schwarzes Fenster öffnen: schließ es nicht.",
    deckStep4:
      "Nutze auf jener Seite zuerst \"Check compatibility\". Wähle dann die Menüs, die du willst.",
    deckStep5:
      "Wenn du fertig bist, drück auf jener Seite \"Quit\". Den Tab zu schließen beendet das Programm nicht. Hast du den Tab aus Versehen geschlossen, drück den Knopf unten noch einmal.",
    deckConfirm:
      "Ich habe das gelesen. Ich weiß, dass andere dieses Programm machen, dass es die Headunit ändert und dass ich das Risiko trage.",
    deckOpenBtn: "Herunterladen, prüfen und öffnen",
    deckOpening: "Wird heruntergeladen und geprüft...",
    deckLost:
      "Diese App hat nicht gesehen, dass das Installationsprogramm mit Quit beendet wurde. Was es gestartet hat, läuft vielleicht noch auf der Headunit. Lass die Zündung an und warte 5 Minuten.",
    deckChecked:
      "Die Datei kommt nur von der GitHub-Seite des Projekts. Sie wird nicht geöffnet, wenn ihr SHA-256 nicht der von GitHub ist oder GitHub keinen angibt. Das zeigt nur, dass es die Datei von GitHub ist, nicht, dass sie sicher ist.",
    deckLinux:
      "iDriveDeck hat kein Installationsprogramm für Linux. Hier lässt sich nur die Seite des Projekts öffnen. Zum Installieren brauchst du einen Computer mit macOS oder Windows.",
    deckProjectBtn: "Seite des Projekts",
    deckReleasesBtn: "Seite der Versionen öffnen",
    deckRecoveryBtn: "Rettungswerkzeug für 0.8.0",
    deckRecoveryHint:
      "Startet deine Headunit seit Version 0.8.0 immer wieder neu, nimm zuerst das Rettungswerkzeug des Projekts. Es liegt auf der Seite von Version 0.7.22: iDriveDeck-Recovery. Der Autor schreibt dort, dass es noch nicht im Auto getestet ist.",
    deckCardDesc:
      "Ein eigenes Programm, das Anzeigen, Fehlercodes und weitere Menüs hinzufügt. Es gehört nicht zu dieser App.",
    deckCardBtn: "Seite Zusatz-Apps öffnen",
    // SSH Open View
    sshOpenTitle: "SSH-Zugang öffnen",
    sshOpenDesc: "Werkzeuge, um SSH auf NBT- und NBT-EVO-Headunits zu öffnen.",
    sshNbtCardTitle: "NBT (iDrive 4) — SSH per USB öffnen",
    sshNbtCardDesc:
      "Wähle deine eigene NBT_SSH.BIN-Datei, die du mit HU Tool erzeugt hast, und schreib sie auf einen FAT32-USB-Stick. Diese App enthält NBT_SSH.BIN nicht.",
    sshNbtValinetNote:
      "Hinweis: valinet/nbt-aacp lässt sich direkt per USB installieren, ohne SSH zu öffnen.",
    nbtBinLabel: "Lokale NBT_SSH.BIN-Datei",
    writeNbtSshBtn: "NBT_SSH.BIN auf USB schreiben",
    writingUsb: "Wird auf USB geschrieben...",
    permanentTitle: "SSH dauerhaft machen",
    permanentHint:
      "Der Stick öffnet SSH nur auf Port 31. Dieser Schritt speichert eine Einstellung auf der Headunit (SYS_DEBUG = 1). Nachdem das Auto geschlafen hat, sollte SSH auf Port 22 antworten. Root-SSH bleibt dann auf der ENET-Seite mit demselben Passwort offen, und eine BMW-Diagnose kann dazu einen Fehler listen. Die App kann diese Einstellung nicht rückgängig machen. Nur für das originale NBT. Drück den Knopf, nachdem der Stick SSH geöffnet hat, während Stick und ENET-Kabel noch stecken.",
    permanentBtn: "SSH dauerhaft machen",
    permanentRunning: "Läuft... Zündung anlassen",

    sshEvoCardTitle: "NBT EVO — SSH-Freischaltoptionen",
    sshEvoOptATitle: "Option A: Bavarian SSH Client (vorübergehend)",
    sshEvoOptADesc:
      "Öffnet vorübergehenden SSH-Zugang bis zum Neustart. Der Entwickler sagt, dass nichts auf der Headunit gespeichert wird. Auf iDrive 4 nicht bestätigt. Für Windows, macOS und Linux per SHA-256 geprüft.",
    launchBavarianBtn: "Bavarian SSH Client starten",
    launching: "Wird gestartet...",

    sshEvoOptBTitle: "Option B: NBT-Evo SSH Unlocker — Xayanix (dauerhaft, mit Risiko)",
    sshEvoOptBDesc:
      "Schreibt auf die Headunit, um SSH dauerhaft zu öffnen oder wieder zu schließen. Bei manchen Besitzern blieb nach einem fehlgeschlagenen Versuch der Bildschirm schwarz und der Ton weg, auch bei Software 007.xxx. Die App öffnet dieses Werkzeug nur bei Software 007.xxx (iDrive 5/6), das ist aber keine Garantie. Auf iDrive 4 geht es nicht. Drück zuerst Test und mach nur weiter, wenn Test die Headunit im Normalzustand findet. Schließ das Fenster, wenn es fertig ist: solange es offen ist, startet keine Installation und keine Entfernung.",
    sshEvoOptBBlackTitle: "Wenn der Bildschirm schwarz ist oder kein Ton kommt, nachdem du dieses Werkzeug genutzt hast",
    sshEvoOptBBlackBody:
      "Drück nicht noch einmal Unlock SSH oder Restore factory: beide schreiben auf die Headunit. Lass die Batterie am Ladegerät und das ENET-Kabel stecken. Drück im Werkzeug Detect, dann Test. Zeigt Test einen aktiven Fehler 026300 oder energy=03, drück Exit transport mode und tippe EXIT. Die Headunit startet dabei möglicherweise neu. Der Entwickler des Werkzeugs hat diesen Knopf noch nicht an einer echten Headunit bestätigt. Hilft er nicht, hör auf und lass \"Delete transport mode\" mit BMW ISTA machen.",
    gatewayIpLabel: "Gateway-IP-Adresse (optional)",
    gatewayIpPlaceholder: "Leer lassen für automatische Suche (z. B. 169.254.199.99)",
    launchXayanixBtn: "Xayanix EVO SSH Unlocker starten",

    // Logs View
    logsTitle: "Sitzungsprotokolle",
    logsDesc:
      "Alle Netzwerk-, USB-, SSH- und Paketprüfprotokolle dieser Sitzung. Beim Speichern entfernt die App die persönlichen Daten, die sie kennt. Schau die Datei trotzdem durch, bevor du sie teilst.",
    logsFilterAll: "Alle",
    logsSearchPlaceholder: "Protokolle durchsuchen...",
    logsClearBtn: "Leeren",
    logsSaveBtn: "Protokolle speichern",
    logsEmpty: "Keine Protokolleinträge zum Anzeigen.",
    logsSavedMsg: "Protokolle gespeichert unter:",
    logsShowMoreBtn: "Mehr anzeigen",

    // About View
    aboutTitle: "Über",
    aboutDesc: "Plattformübergreifendes Installations- und Diagnosewerkzeug für Headunit-Pakete.",
    aboutInfoTitle: "App-Informationen",
    aboutVersion: "Version",
    aboutPlatform: "Plattform",
    aboutRepo: "Repository",
    aboutLogFile: "Protokolldatei",
    aboutCacheDir: "Cache-Ordner",
    aboutOpenRepo: "GitHub-Repository öffnen",

    updaterTitle: "App-Updates",
    updaterDesc: "Nach neuen Versionen von koraykarcan/idrive-installer suchen.",
    updaterCheckBtn: "Nach Updates suchen",
    updaterChecking: "Updates werden gesucht...",
    updaterUpToDate: "Die App ist aktuell.",
    updaterAvailable: "Neue Version verfügbar:",
    updaterDownloadInstallBtn: "Herunterladen & installieren",
    updaterInstalling: "Update wird heruntergeladen und installiert...",
    updaterRelaunchBtn: "App neu starten",
    updaterReadyRelaunch: "Update installiert. Starte die App neu, damit die Änderungen gelten.",
    updaterRelaunchFailed: "Die App konnte nicht neu starten. Schließ sie und öffne sie wieder.",
    updaterUnavailable: "Updates konnten nicht geprüft werden (du bist vielleicht offline oder nutzt einen unsignierten Dev-Build).",

    creditsTitle: "Danksagungen & Hinweise zu Drittanbietern",
    creditsIntro:
      "Dieses Werkzeug baut auf der Arbeit der Projekte und Community-Beitragenden unten auf. Jedes Paket bleibt unter seiner eigenen Lizenz und wird direkt aus seinem Repository geladen.",
    disclaimerText:
      "Dies ist ein unabhängiges Open-Source-Werkzeug und steht in keiner Verbindung zur BMW AG, MINI oder Apple Inc. und wird von ihnen weder unterstützt noch gesponsert.",
  },
} as const;

export type TranslationKey = keyof typeof translations.tr;

let currentLang: Lang = loadInitialLang();
const listeners = new Set<() => void>();

function loadInitialLang(): Lang {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (isLang(saved)) return saved;
  } catch {
    // ignore storage errors
  }
  // First start: Turkish systems get Turkish, German systems get German, everyone else English.
  const system = navigator.language.toLowerCase();
  if (system.startsWith("tr")) return "tr";
  if (system.startsWith("de")) return "de";
  return "en";
}

export function getLang(): Lang {
  return currentLang;
}

export function setLang(lang: Lang): void {
  if (currentLang === lang) return;
  currentLang = lang;
  document.documentElement.lang = lang;
  try {
    localStorage.setItem(STORAGE_KEY, lang);
  } catch {
    // ignore storage errors
  }
  for (const fn of listeners) fn();
}

export function onLangChange(fn: () => void): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

export function t(key: TranslationKey): string {
  return translations[currentLang][key];
}
