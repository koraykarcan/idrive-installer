# iDrive Installer

[English](README.md) | **Deutsch** | [Türkçe](README.tr.md)

[![Latest Release](https://img.shields.io/github/v/release/koraykarcan/idrive-installer?include_prereleases&label=release&color=0a84ff)](https://github.com/koraykarcan/idrive-installer/releases)
[![Total Downloads](https://img.shields.io/github/downloads/koraykarcan/idrive-installer/total?label=downloads&color=2ea44f)](https://github.com/koraykarcan/idrive-installer/releases)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-5b7083)](LICENSE)
[![GitHub Sponsors](https://img.shields.io/badge/Sponsor-GitHub-ea4aaa?logo=githubsponsors)](https://github.com/sponsors/koraykarcan)
[![Ko-fi](https://img.shields.io/badge/Support-Ko--fi-ff5e5b?logo=ko-fi&logoColor=white)](https://ko-fi.com/koraykarcan)

Installiert CarPlay und Android Auto auf BMW-Headunits von einem **macOS-, Windows- oder Linux**-Computer. Die App gibt es auf Englisch, Deutsch und Türkisch und startet in der Sprache deines Systems.

> [!WARNING]
> Diese Pakete sind experimentell und ändern die Software deiner Headunit. Stell das Auto vor dem Start auf P, schalte die Zündung ein und prüf, dass die Batterie geladen und das Kabel fest gesteckt ist. Du nutzt das auf eigenes Risiko.

![Seite Meine Headunit finden](docs/screenshots/find-my-unit-en.png)

## Welche Headunit habe ich?

Jedes Paket passt nur zu einer Headunit. Am schnellsten erkennst du sie am Namen der Navigationskarte im Auto:

1. Drück im Auto **MENU** und öffne **Navigation**.
2. Drück **OPTION** und wähle **Navigationssystem-Version**. Bei manchen Autos liegt das unter **Einstellungen > Position und Version**.
3. Such im Kartennamen nach einem dieser Wörter, zum Beispiel *Road Map EUROPE **Next** 2022-1*:

| Kartenname | Headunit | Jahre (ca.) | Unterstützt |
|---|---|---|---|
| **Next** | NBT (iDrive 4) | 2012–2018 | Ja |
| **Evo** | NBT EVO (iDrive 4, 5 oder 6) | 2014 und später | Ja, iDrive 4 hat in der App eine eigene Seite |
| **Way** | EntryNav2 (Entry Evo) | 2016 und später | Ja |
| **Premium** | CIC HIGH (iDrive 3) | 2008–2016 | Ja |
| **Route** | EntryNav, erste Generation | 2013–2017 | Nein |
| **Move** | CHAMP2 (Business) | 2010–2014 | Nein |
| **Live**, **Joy** | MGU (iDrive 7 und später) | 2018 und später | Nein |
| **Professional** | CCC | bis 2008 | Nein |

Das Aussehen des Menüs reicht nicht: NBT EVO und EntryNav2 nutzen beide die ID5- / ID6-Menüs.

Die Seite **Meine Headunit finden** in der App macht das für dich. Sie kann die Headunit auch direkt über ein ENET-Kabel fragen. Das ist der sicherste Weg und geht auch ohne Navigation. Dafür muss SSH offen sein, und für CIC HIGH geht es nicht.

<sub>Kartennamen und Daten stammen aus den BMW-Servicehinweisen [SI B65 13 12](https://static.nhtsa.gov/odi/tsbs/2022/MC-10214990-9999.pdf) und [Head Unit Identification](https://static.nhtsa.gov/odi/tsbs/2018/MC-10152674-9999.pdf).</sub>

## Download

Hol dir die Datei für deinen Computer von der [Releases-Seite](https://github.com/koraykarcan/idrive-installer/releases):

| Computer | Datei |
|---|---|
| macOS (Apple silicon und Intel) | `..._universal.dmg` |
| Windows | `..._x64-setup.exe` |
| Linux | `.AppImage`, `.deb` oder `.rpm` |

Die App ist nicht mit einem bezahlten Apple- oder Microsoft-Zertifikat signiert, deshalb warnt dein Computer beim ersten Start:

- **macOS:** öffne **Systemeinstellungen > Datenschutz & Sicherheit** und wähle **Dennoch öffnen**.
- **Windows:** wähle im SmartScreen-Fenster **Weitere Informationen > Trotzdem ausführen**.

## Ein Paket installieren

Zum ersten Mal? Öffne in der App die Seite **So installierst du**. Dort steht, was deine Headunit braucht, und jeder Schritt. Die Seite geht auch ohne Internet.

**Du brauchst:** ein ENET-Kabel und SSH-Zugang zur Headunit, oder einen FAT32-USB-Stick für Pakete mit USB.

1. Öffne zu Hause, solange du Internet hast, die Seite deiner Headunit und wähle **Vorab herunterladen**. Im Auto gibt es kein Internet.
2. Steck im Auto das Kabel ein und wähle **Headunit automatisch finden**.
3. Wähle **Headunit prüfen**. Das liest nur. Passt die Headunit nicht, sperrt die App die Installation.
4. Wähle **Paket installieren** und starte die Headunit neu, wenn du bereit bist. **Paket entfernen** liegt auf derselben Seite.

Ist SSH zu, sieh auf der Seite **SSH öffnen** nach. Für NBT und NBT EVO mit iDrive 5 oder 6 gibt es dort Freischaltwerkzeuge. Auf iDrive 4 lässt sich nur die vorübergehende Bavarian-Option versuchen, und niemand hat bestätigt, dass sie dort geht.

## Unterstützte Headunits und Pakete

| Headunit | Paket | Projekt | Weg | Status |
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

## Funktionen

- **Findet deine Headunit** über den Kartennamen oder per Kabel.
- **Prüft vor dem Schreiben:** ein Paket für eine andere Headunit wird abgelehnt.
- **Versionswahl:** wählt die neueste Version jedes Projekts. Versionen, die das Projekt als Vorabversion markiert, erscheinen, wenn du **Vorabversion** anhakst.
- **Übersteht eine kurze Unterbrechung (NBT, valinet):** bricht die Verbindung beim Senden der Dateien ab, wartet die App und sendet nur die fehlenden.
- **Geht offline:** heruntergeladene Pakete bleiben auf deinem Computer für die Nutzung im Auto.
- **Geprüfte Downloads:** prüft SHA-256, wann immer das Projekt es veröffentlicht, auch später ohne Internet. Eine Datei, die sich nicht prüfen lässt, ist mit **Nicht geprüft** markiert.
- **SSH-Helfer:** schreibt deine eigene `NBT_SSH.BIN` für NBT auf USB und startet `bavarian-ssh-client` oder `Xayanix/nbt-evo-ssh-unlocker` für NBT EVO. Das zweite öffnet sich nur bei Software `007.xxx`, das ist keine Garantie: auch dort hatten Besitzer schwarze Bildschirme. Drück darin zuerst **Test**.
- **Zusatz-Apps von anderen (NBT EVO iDrive 6, EntryNav2):** lädt unter macOS und Windows das offizielle Installationsprogramm von [iDriveDeck](https://github.com/inotbarnacle/iDriveDeck) herunter, öffnet es nur, wenn sein SHA-256 der von GitHub ist, und installiert selbst nichts davon. Seine Teile haben verschiedene Lizenzen, siehe [NOTICE.md](NOTICE.md).
- **Dauerhaftes SSH (NBT):** speichert die Einstellung, mit der SSH nach der USB-Freischaltung auf Port 22 antwortet. Es speichert nichts, außer die Headunit bestätigt den Wert.
- **BMW-Onlinedienste (NBT):** findet die Prüfung, dass die SSH-Freischaltdatei sie blockiert, kann die App den Starteintrag dieser Datei aus- und wieder einschalten.
- **Notfall-USB-Stick (NBT):** hält CarPlay / Android Auto aus, wenn iDrive immer wieder neu startet.
- **Protokolle:** zeigt jeden Schritt und speichert ihn in eine Datei. Speichert auch die Protokolle eines NBT, NBT EVO oder EntryNav2 als Zip-Datei. Die App entfernt die persönlichen Daten, die sie kennt, und schickt niemandem etwas.
- **Prüfen (NBT):** liest, was geht, was nicht und was als Nächstes zu tun ist. Ändert nichts an der Headunit.
- **Aktualisiert sich selbst,** Beta-Versionen eingeschlossen, mit signierten Updates.

## Fehlerbehebung

| Problem | Was du versuchen kannst |
|---|---|
| Keine Headunit gefunden | Prüf ENET-Kabel und Zündung. Tippe dann die Adresse selbst: `169.254.1.0` für EntryNav2, meist `169.254.199.99` für NBT und NBT EVO |
| Anmeldung fehlgeschlagen | Prüf das Root-Passwort. Auf einem entsperrten NBT EVO leer lassen |
| Verbindung auf Port 22 abgelehnt | Probier Port 31, den die NBT-Freischaltdatei öffnet. **SSH dauerhaft machen** auf der Seite **SSH-Zugang öffnen** öffnet Port 22 |
| USB-Stick wird nicht angenommen | Formatiere ihn als FAT32 |

Kommst du nicht weiter? [Öffne ein Issue](https://github.com/koraykarcan/idrive-installer/issues/new/choose) und häng die Datei von **Protokolle der Headunit speichern** auf der Seite deiner Headunit an, oder von **Protokolle > Protokolle speichern**. Schau sie zuerst durch: die App entfernt nur die persönlichen Daten, die sie kennt.

## Entwicklung

```bash
npm install
npm run tauri dev
```

Tests:

```bash
npm run build && npm test
cd src-tauri && cargo test
```

Jeder Text auf dem Bildschirm steht in [`src/i18n.ts`](src/i18n.ts). Meldungen der Rust-Seite sind auf Englisch, mit türkischen und deutschen Fassungen in [`src/backendText.ts`](src/backendText.ts).

## Mitwirkende

- **Koray Karcan** ([@koraykarcan](https://github.com/koraykarcan))
- **Oğuz Karcan** ([@oguzkarcan](https://github.com/oguzkarcan))

## Unterstützung

Die App ist kostenlos und Open Source, und keine Funktion ist kostenpflichtig. Wenn du die Entwicklung unterstützen möchtest:

- **GitHub Sponsors:** https://github.com/sponsors/koraykarcan
- **Ko-fi:** https://ko-fi.com/koraykarcan

## Lizenz

**GNU General Public License v3.0**, siehe [LICENSE](LICENSE) und [NOTICE.md](NOTICE.md). Headunit-Pakete gehören nicht zu diesem Repository. Sie werden von ihren eigenen GitHub-Releases geladen und behalten ihre eigenen Lizenzen.

Dieses Projekt steht in keiner Verbindung zur BMW AG, MINI oder Apple Inc.
