# iDrive Installer

[![Latest Release](https://img.shields.io/github/v/release/koraykarcan/idrive-installer?include_prereleases&label=release&color=0a84ff)](https://github.com/koraykarcan/idrive-installer/releases)
[![Total Downloads](https://img.shields.io/github/downloads/koraykarcan/idrive-installer/total?label=downloads&color=2ea44f)](https://github.com/koraykarcan/idrive-installer/releases)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-5b7083)](LICENSE)
[![GitHub Sponsors](https://img.shields.io/badge/Sponsor-GitHub-ea4aaa?logo=githubsponsors)](https://github.com/sponsors/koraykarcan)
[![Ko-fi](https://img.shields.io/badge/Support-Ko--fi-ff5e5b?logo=ko-fi&logoColor=white)](https://ko-fi.com/koraykarcan)

Cross-platform (**macOS, Linux, Windows**) desktop installer for BMW head unit CarPlay & Android Auto projects, built with **Tauri 2 + Rust**.

> **Uyarı / Warning:** Bu uygulama araç ünitesinde değişiklik yapan deneysel yazılımları kurar. Kurulum sırasında araç P konumunda, kontak açık, akü yeterli ve kablo takılı olmalıdır. Kullanım sorumluluğu kullanıcıya aittir.

## Ekran Görüntüleri / Screenshots

| Ünite Kurulumu (EntryNav2 / NBT / NBT EVO) | SSH Erişimi Aç |
|---|---|
| ![Unit Install](docs/screenshots/entrynav2.png) | ![SSH Open](docs/screenshots/ssh-open.png) |

<details>
<summary>Canlı Oturum Kayıtları / Live Session Logs</summary>

![Logs](docs/screenshots/logs.png)

</details>

## Desteklenen Üniteler ve Projeler / Supported Head Units & Projects

| Ünite / Head Unit | Paket / Package | Kaynak Repo / Upstream | Durum / Status |
|---|---|---|---|
| **EntryNav2** | Apple CarPlay | [`oguzkarcan/EntryNav2-CarPlay`](https://github.com/oguzkarcan/EntryNav2-CarPlay) | Beta |
| **EntryNav2** | Android Auto | [`Jiraiya43/EntryNav2-Android-Auto`](https://github.com/Jiraiya43/EntryNav2-Android-Auto) | Beta |
| **NBT (iDrive 4)** | CarPlay & Android Auto | [`JayJay3071/nbt-android-auto`](https://github.com/JayJay3071/nbt-android-auto) | Beta |
| **NBT (iDrive 4)** | CarPlay & Android Auto (SSH / USB) | [`valinet/nbt-aacp`](https://github.com/valinet/nbt-aacp) | Beta |
| **NBT EVO (iDrive 5/6)** | CarPlay Advanced Settings | [`st1ng/nbtevo-carplay-advanced`](https://github.com/st1ng/nbtevo-carplay-advanced) | Beta |
| **NBT EVO (iDrive 5/6)** | Android Auto (NBT-AAD) | [`Sq00ky/Supra-iDrive6-Android-Auto`](https://github.com/Sq00ky/Supra-iDrive6-Android-Auto) | Beta |
| **CIC HIGH** | Android Auto (AAPlugin, USB) | [`josemalm32/bmw-cic-androidauto`](https://github.com/josemalm32/bmw-cic-androidauto) | Beta |
| **CIC HIGH** | Apple CarPlay (CPPlugin, USB) | [`wdijahah/bmw-cic-mmi`](https://github.com/wdijahah/bmw-cic-mmi) | Beta |

## Özellikler / Features

- **Çapraz Platform:** macOS (`.dmg`), Windows (`.exe` / `.msi`) ve Linux (`.AppImage` / `.deb`).
- **Sürüm Seçici (Stable / Beta / Pre-release):** Her repo için GitHub Releases üzerinden normal, beta ve pre-release sürümlerini listeler, SHA-256 doğrulaması yapar ve çevrimdışı (araçta internetsiz) kurulum için yerel önbelleğe alır.
- **Ünite Uyumluluk Kontrolü:** Kurulum öncesi üniteyi salt-okunur sorgular; yanlış ünite seçildiyse dosya gönderimini engeller.
- **SSH Açma Yardımcıları:**
  - NBT: Kullanıcının kendi `NBT_SSH.BIN` dosyasını FAT32 USB belleğe yazar (uygulamaya gömülü değildir).
  - NBT EVO: `bavarian-ssh-client` (Win/macOS/Linux SHA-256 doğrulamalı) ve `Xayanix/nbt-evo-ssh-unlocker` (sadece `007.xxx` SVK doğrulaması geçerse açılır).
- **Kayıtlar (Logs):** Canlı kurulum kayıtları ve tek tıkla dosyaya kaydetme.
- **Otomatik Güncelleme:** Tauri 2 imzalı güncelleyici ile yeni sürümleri uygulama içinden indirip kurar.

## Geliştirme / Development

```bash
npm install
npm run tauri dev
```

Testler:
```bash
npm run build
cd src-tauri && cargo test
```

## Katkıda Bulunanlar / Contributors

- **Koray Karcan** ([@koraykarcan](https://github.com/koraykarcan))
- **Oğuz Karcan** ([@oguzkarcan](https://github.com/oguzkarcan))

## Destek / Support

Bu uygulama tamamen ücretsiz ve açık kaynaklıdır (GPL-3.0); hiçbir özellik ödeme arkasında değildir. Geliştirmeyi gönüllü olarak desteklemek isterseniz:

- **GitHub Sponsors:** https://github.com/sponsors/koraykarcan
- **Ko-fi:** https://ko-fi.com/koraykarcan

## Lisans / License

**GNU General Public License v3.0 (GPL-3.0)** — bkz. [LICENSE](LICENSE) ve [NOTICE.md](NOTICE.md).
Üçüncü parti araç ünitesi paketleri bu repoya dahil edilmez; resmi GitHub sürümlerinden anlık indirilir ve kendi lisanslarına tabidir.
