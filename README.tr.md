# iDrive Installer

[English](README.md) | [Deutsch](README.de.md) | **Türkçe**

[![Latest Release](https://img.shields.io/github/v/release/koraykarcan/idrive-installer?include_prereleases&label=release&color=0a84ff)](https://github.com/koraykarcan/idrive-installer/releases)
[![Total Downloads](https://img.shields.io/github/downloads/koraykarcan/idrive-installer/total?label=downloads&color=2ea44f)](https://github.com/koraykarcan/idrive-installer/releases)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-5b7083)](LICENSE)
[![GitHub Sponsors](https://img.shields.io/badge/Sponsor-GitHub-ea4aaa?logo=githubsponsors)](https://github.com/sponsors/koraykarcan)
[![Ko-fi](https://img.shields.io/badge/Support-Ko--fi-ff5e5b?logo=ko-fi&logoColor=white)](https://ko-fi.com/koraykarcan)

BMW araç ünitelerine **macOS, Windows veya Linux** bilgisayardan CarPlay ve Android Auto kurar. Uygulama Türkçe, Almanca ve İngilizcedir, sisteminizin diliyle açılır.

> [!WARNING]
> Bu paketler deneyseldir ve ünitenizin yazılımını değiştirir. Başlamadan önce aracı P konumuna alın, kontağı açın, akünün dolu ve kablonun sağlam takılı olduğundan emin olun. Kullanım sorumluluğu size aittir.

![Ünitemi Bul sayfası](docs/screenshots/find-my-unit-tr.png)

## Hangi ünite var?

Her paket tek bir üniteye uyar. Ünitenizi öğrenmenin en kısa yolu, araçtaki navigasyon haritasının adına bakmaktır:

1. Araçta **MENU** düğmesine basıp **Navigasyon**'u açın.
2. **OPTION** düğmesine basın ve **Navigasyon sistemi sürümü**'nü seçin. Bazı araçlarda **Ayarlar > Konum ve sürüm** altındadır.
3. Harita adında şu kelimelerden birini arayın. Örnek: *Road Map EUROPE **Next** 2022-1*

| Harita adı | Ünite | Yıllar (yaklaşık) | Destek |
|---|---|---|---|
| **Next** | NBT (iDrive 4) | 2012–2018 | Var |
| **Evo** | NBT EVO (iDrive 4, 5 veya 6) | 2014 ve sonrası | Var, iDrive 4'ün uygulamada ayrı sayfası var |
| **Way** | EntryNav2 (Entry Evo) | 2016 ve sonrası | Var |
| **Premium** | CIC HIGH (iDrive 3) | 2008–2016 | Var |
| **Route** | EntryNav, ilk nesil | 2013–2017 | Yok |
| **Move** | CHAMP2 (Business) | 2010–2014 | Yok |
| **Live**, **Joy** | MGU (iDrive 7 ve sonrası) | 2018 ve sonrası | Yok |
| **Professional** | CCC | 2008'e kadar | Yok |

Menünün görünümü yetmez: NBT EVO ve EntryNav2 aynı ID5 / ID6 menülerini kullanır.

Uygulamadaki **Ünitemi Bul** sayfası bunu sizin için yapar. ENET kablosuyla doğrudan üniteye de sorabilir. Bu en kesin yoldur ve navigasyonu olmayan araçlarda da çalışır. Bunun için SSH açık olmalıdır; CIC HIGH bu yolla bulunamaz.

<sub>Harita adları ve tarihler BMW servis bültenlerinden alınmıştır: [SI B65 13 12](https://static.nhtsa.gov/odi/tsbs/2022/MC-10214990-9999.pdf) ve [Head Unit Identification](https://static.nhtsa.gov/odi/tsbs/2018/MC-10152674-9999.pdf).</sub>

## İndirme

Bilgisayarınıza uygun dosyayı [Releases sayfasından](https://github.com/koraykarcan/idrive-installer/releases) indirin:

| Bilgisayar | Dosya |
|---|---|
| macOS (Apple silicon ve Intel) | `..._universal.dmg` |
| Windows | `..._x64-setup.exe` |
| Linux | `.AppImage`, `.deb` veya `.rpm` |

Uygulama ücretli bir Apple veya Microsoft sertifikasıyla imzalı değildir, bu yüzden bilgisayarınız ilk açılışta uyarır:

- **macOS:** **Sistem Ayarları > Gizlilik ve Güvenlik** bölümünde **Yine de Aç**'ı seçin.
- **Windows:** SmartScreen penceresinde **Ek bilgi > Yine de çalıştır**'ı seçin.

## Paket kurma

İlk kez kuruyorsanız uygulamadaki **Nasıl Kurulur** sayfasını açın. Üniteniz için gerekenleri ve bütün adımları anlatır, internet olmadan da çalışır.

**Gerekenler:** ENET kablosu ve ünitede SSH erişimi. USB ile kurulan paketler için FAT32 USB bellek.

1. Evde internet varken ünitenizin sayfasını açıp **Önceden İndir**'i seçin. Araçta internet olmaz.
2. Araçta kabloyu takıp **Üniteyi Otomatik Bul**'u seçin.
3. **Üniteyi Kontrol Et**'i seçin. Bu adım yalnızca okur. Ünite uyuşmazsa uygulama kurulumu engeller.
4. **Paketi Kur**'u seçin, hazır olduğunuzda üniteyi yeniden başlatın. **Paketi Kaldır** da aynı sayfadadır.

SSH kapalıysa **SSH Aç** sayfasına bakın. NBT ve iDrive 5/6'lı NBT EVO için açma araçları var. iDrive 4'te yalnızca geçici Bavarian seçeneği denenebilir, orada çalıştığı doğrulanmadı.

<details>
<summary>Diğer ekran görüntüleri</summary>

![Ünite sayfası](docs/screenshots/entrynav2.png)
![SSH Aç sayfası](docs/screenshots/ssh-open.png)
![Kayıtlar sayfası](docs/screenshots/logs.png)

</details>

## Desteklenen üniteler ve paketler

| Ünite | Paket | Proje | Yöntem | Durum |
|---|---|---|---|---|
| **EntryNav2** | Apple CarPlay | [`oguzkarcan/EntryNav2-CarPlay`](https://github.com/oguzkarcan/EntryNav2-CarPlay) | SSH | Beta |
| **EntryNav2** | Android Auto | [`Jiraiya43/EntryNav2-Android-Auto`](https://github.com/Jiraiya43/EntryNav2-Android-Auto) | SSH | Beta |
| **NBT** | CarPlay & Android Auto | [`JayJay3071/nbt-android-auto`](https://github.com/JayJay3071/nbt-android-auto) | SSH | Beta |
| **NBT** | CarPlay & Android Auto | [`valinet/nbt-aacp`](https://github.com/valinet/nbt-aacp) | SSH / USB | Beta |
| **NBT EVO** | CarPlay Advanced Settings | [`st1ng/nbtevo-carplay-advanced`](https://github.com/st1ng/nbtevo-carplay-advanced) | SSH | Beta |
| **NBT EVO** | Android Auto (NBT-AAD) | [`Sq00ky/Supra-iDrive6-Android-Auto`](https://github.com/Sq00ky/Supra-iDrive6-Android-Auto) | SSH | Beta |
| **NBT EVO, iDrive 4** | CarPlay & Android Auto | [`cars-done/NBT-EVO-ID4-AACP`](https://github.com/cars-done/NBT-EVO-ID4-AACP) | SSH | Beta |
| **CIC HIGH** | Android Auto (AAPlugin) | [`josemalm32/bmw-cic-androidauto`](https://github.com/josemalm32/bmw-cic-androidauto) | USB | Beta |
| **CIC HIGH** | Apple CarPlay (CPPlugin) | [`wdijahah/bmw-cic-mmi`](https://github.com/wdijahah/bmw-cic-mmi) | USB | Beta |

## Özellikler

- **Ünitenizi bulur:** harita adından veya kabloyla.
- **Yazmadan önce denetler:** başka bir ünitenin paketini kurmaz.
- **Sürüm seçimi:** her projenin en yeni sürümünü seçer. Projenin deneme sürümü (pre-release) olarak işaretledikleri, **Deneme sürümü (Pre-release)** kutusu işaretlenince listelenir.
- **Kısa kesintide sürdürür (NBT, valinet):** dosyalar gönderilirken bağlantı koparsa program bekler ve yalnızca eksik olanları gönderir.
- **İnternetsiz çalışır:** indirilen paketler araçta kullanılmak üzere bilgisayarınızda kalır.
- **Doğrulanmış indirme:** proje yayımladığında SHA-256 değerini denetler, sonra internet olmadan da. Denetlenemeyen dosyanın yanında **Doğrulanmadı** yazar.
- **SSH yardımcıları:** NBT için kendi `NBT_SSH.BIN` dosyanızı USB belleğe yazar. NBT EVO için `bavarian-ssh-client` veya `Xayanix/nbt-evo-ssh-unlocker` aracını başlatır. İkincisi yalnızca `007.xxx` yazılımda açılır, ama bu bir güvence değildir: orada da ekranı kararan araç sahipleri oldu. O programda önce **Test** düğmesine basın.
- **Başkalarının ek uygulamaları (NBT EVO iDrive 6, EntryNav2):** macOS ve Windows'ta [iDriveDeck](https://github.com/inotbarnacle/iDriveDeck) projesinin resmi kurulum programını indirir, yalnızca SHA-256 değeri GitHub'dakiyle aynıysa açar ve ondan kendisi hiçbir şey kurmaz. Açık kaynak lisanslı değildir, yalnızca kişisel kullanım içindir.
- **Kalıcı SSH (NBT):** USB ile açılan SSH'nin 22 numaralı porttan yanıt vermesini sağlayan ayarı kaydeder. Ünite değeri doğrulamazsa hiçbir şey kaydetmez.
- **BMW çevrimiçi hizmetleri (NBT):** kontrol, SSH kilit açma dosyasının bunları engellediğini bulursa program o dosyanın başlangıç kaydını kapatabilir ve yeniden açabilir.
- **Acil durum USB belleği (NBT):** iDrive sürekli yeniden başlıyorsa CarPlay / Android Auto'yu kapalı tutar.
- **Kayıtlar:** her adımı gösterir ve dosyaya kaydeder. NBT, NBT EVO ve EntryNav2 ünitelerinin kayıtlarını da zip dosyası olarak kaydeder. Program tanıdığı kişisel verileri çıkarır ve hiç kimseye bir şey göndermez.
- **Kontrol (NBT):** neyin çalıştığını, neyin çalışmadığını ve ne yapmanız gerektiğini gösterir. Ünitede hiçbir şeyi değiştirmez.
- **Kendini günceller:** beta sürümler dahil, imzalı güncellemelerle.

## Sorun giderme

| Sorun | Ne yapmalı |
|---|---|
| Ünite bulunamıyor | ENET kablosunu ve kontağı kontrol edin. Sonra adresi elle yazın: EntryNav2 için `169.254.1.0`, NBT ve NBT EVO için genellikle `169.254.199.99` |
| Giriş başarısız | root parolasını kontrol edin. Kilidi açılmış NBT EVO'da boş bırakın |
| 22 numaralı porta bağlanılamıyor | 31 numaralı portu deneyin; NBT açma dosyası bu portu açar. **SSH Erişimi Aç** sayfasındaki **SSH'yi Kalıcı Yap** düğmesi 22 numaralı portu açar |
| USB bellek kabul edilmiyor | Belleği FAT32 olarak biçimlendirin |

Çözülmediyse [sorun bildirin](https://github.com/koraykarcan/idrive-installer/issues/new/choose) ve ünitenizin sayfasındaki **Ünite Kayıtlarını Kaydet** veya **Kayıtlar > Kayıtları Kaydet** ile aldığınız dosyayı ekleyin. Önce dosyaya göz atın: program yalnızca tanıdığı kişisel verileri çıkarır.

## Geliştirme

```bash
npm install
npm run tauri dev
```

Testler:

```bash
npm run build && npm test
cd src-tauri && cargo test
```

Ekrandaki tüm metinler [`src/i18n.ts`](src/i18n.ts) dosyasındadır. Rust tarafının mesajları İngilizcedir, Türkçe ve Almanca karşılıkları [`src/backendText.ts`](src/backendText.ts) dosyasındadır.

## Katkıda bulunanlar

- **Koray Karcan** ([@koraykarcan](https://github.com/koraykarcan))
- **Oğuz Karcan** ([@oguzkarcan](https://github.com/oguzkarcan))

## Destek

Uygulama ücretsiz ve açık kaynaklıdır, hiçbir özellik ödeme arkasında değildir. Geliştirmeyi desteklemek isterseniz:

- **GitHub Sponsors:** https://github.com/sponsors/koraykarcan
- **Ko-fi:** https://ko-fi.com/koraykarcan

## Lisans

**GNU General Public License v3.0**, bkz. [LICENSE](LICENSE) ve [NOTICE.md](NOTICE.md). Ünite paketleri bu repoda yer almaz. Kendi GitHub sürümlerinden indirilir ve kendi lisanslarına tabidir.

Bu projenin BMW AG, MINI veya Apple Inc. ile bağlantısı yoktur.
