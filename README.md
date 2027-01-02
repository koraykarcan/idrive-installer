# iDrive Installer

**English** | [Deutsch](README.de.md) | [Türkçe](README.tr.md)

[![Latest Release](https://img.shields.io/github/v/release/koraykarcan/idrive-installer?include_prereleases&label=release&color=0a84ff)](https://github.com/koraykarcan/idrive-installer/releases)
[![Total Downloads](https://img.shields.io/github/downloads/koraykarcan/idrive-installer/total?label=downloads&color=2ea44f)](https://github.com/koraykarcan/idrive-installer/releases)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-5b7083)](LICENSE)
[![GitHub Sponsors](https://img.shields.io/badge/Sponsor-GitHub-ea4aaa?logo=githubsponsors)](https://github.com/sponsors/koraykarcan)
[![Ko-fi](https://img.shields.io/badge/Support-Ko--fi-ff5e5b?logo=ko-fi&logoColor=white)](https://ko-fi.com/koraykarcan)

Installs CarPlay and Android Auto on BMW head units from a **macOS, Windows or Linux** computer. The app is in English, German and Turkish and starts in your system's language.

> [!WARNING]
> These packages are experimental and change the software of your head unit. Before you start, put the car in Park, turn the ignition on, and make sure the battery is charged and the cable is firmly connected. You use this at your own risk.

![Find My Unit page](docs/screenshots/find-my-unit-en.png)

## Which head unit do I have?

Each package fits one head unit only. The quickest way to tell is the name of the car's navigation map:

1. In the car, press **MENU** and open **Navigation**.
2. Press **OPTION** and choose **Navigation system version**. In some cars it is under **Settings > Position and version**.
3. Look for one of these words in the map's name, for example *Road Map EUROPE **Next** 2022-1*:

| Map name | Head unit | Years (approx.) | Supported |
|---|---|---|---|
| **Next** | NBT (iDrive 4) | 2012–2018 | Yes |
| **Evo** | NBT EVO (iDrive 4, 5 or 6) | 2014 and later | Yes, iDrive 4 has its own page in the app |
| **Way** | EntryNav2 (Entry Evo) | 2016 and later | Yes |
| **Premium** | CIC HIGH (iDrive 3) | 2008–2016 | Yes |
| **Route** | EntryNav, first generation | 2013–2017 | No |
| **Move** | CHAMP2 (Business) | 2010–2014 | No |
| **Live**, **Joy** | MGU (iDrive 7 and later) | 2018 and later | No |
| **Professional** | CCC | until 2008 | No |

The menu's look is not enough: NBT EVO and EntryNav2 both use the ID5 / ID6 menus.

The app's **Find My Unit** page does this for you. It can also ask the head unit directly over an ENET cable, which is the most certain way and works without navigation. This needs SSH to be open and does not work for CIC HIGH.

<sub>Map names and dates come from BMW service bulletins [SI B65 13 12](https://static.nhtsa.gov/odi/tsbs/2022/MC-10214990-9999.pdf) and [Head Unit Identification](https://static.nhtsa.gov/odi/tsbs/2018/MC-10152674-9999.pdf).</sub>

## Download

Get the file for your computer from the [Releases page](https://github.com/koraykarcan/idrive-installer/releases):

| Computer | File |
|---|---|
| macOS (Apple silicon and Intel) | `..._universal.dmg` |
| Windows | `..._x64-setup.exe` |
| Linux | `.AppImage`, `.deb` or `.rpm` |

The app is not signed with a paid Apple or Microsoft certificate, so your computer warns you the first time:

- **macOS:** open **System Settings > Privacy & Security** and choose **Open Anyway**.
- **Windows:** in the SmartScreen window, choose **More info > Run anyway**.

## Install a package

First time? Open the **How to Install** page in the app. It lists what your head unit needs and every step, and works without internet.

**You need:** an ENET cable and SSH access to the head unit, or a FAT32 USB stick for packages marked USB.

1. At home, while you have internet, open your unit's page and choose **Pre-download**. The car has no internet.
2. In the car, connect the cable and choose **Auto-Discover Unit**.
3. Choose **Probe Head Unit**. This only reads. If the unit doesn't match, the app blocks the install.
4. Choose **Install Package**, then restart the head unit when you are ready. **Uninstall Package** is on the same page.

If SSH is closed, see the **Open SSH** page. For NBT and NBT EVO with iDrive 5 or 6 it has unlock tools. On iDrive 4 only the temporary Bavarian option can be tried, and nobody has confirmed that it works there.

## Supported head units and packages

| Head unit | Package | Project | Method | Status |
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

## Features

- **Finds your head unit** by map name or over the cable.
- **Checks before writing:** a package for another head unit is refused.
- **Choice of versions:** selects the newest release of each project. Versions that the project marks as pre-release are listed when you tick **Pre-release**.
- **Survives a short interruption (NBT, valinet):** if the connection drops while the files are sent, the app waits and sends only the missing ones.
- **Works offline:** downloaded packages are kept on your computer for use in the car.
- **Verified downloads:** checks SHA-256 whenever the project publishes it, also later without internet. A file that cannot be checked is marked **Not verified**.
- **SSH helpers:** writes your own `NBT_SSH.BIN` to USB for NBT, and starts `bavarian-ssh-client` or `Xayanix/nbt-evo-ssh-unlocker` for NBT EVO. The second one opens only on `007.xxx` software, which is no guarantee: owners had black screens there too. Press **Test** in it first.
- **Extra apps by others (NBT EVO iDrive 6, EntryNav2):** downloads the official installer of [iDriveDeck](https://github.com/inotbarnacle/iDriveDeck) on macOS and Windows, opens it only if its SHA-256 is the one on GitHub, and installs nothing of it by itself. Its parts have different licenses, see [NOTICE.md](NOTICE.md).
- **Permanent SSH (NBT):** stores the setting with which SSH answers on port 22 after the USB unlock. It stores nothing unless the unit confirms the value.
- **BMW online services (NBT):** when the check finds that the SSH unlock file blocks them, the app can switch the start entry of that file off, and on again.
- **Emergency USB stick (NBT):** keeps CarPlay / Android Auto off when iDrive restarts again and again.
- **Logs:** shows every step and saves it to a file. Also saves the logs of an NBT, NBT EVO or EntryNav2 as a zip file. The app removes the personal data that it knows and sends nothing to anybody.
- **Check (NBT):** reads what works, what does not and what to do next. Changes nothing on the head unit.
- **Updates itself,** beta versions included, with signed updates.

## Troubleshooting

| Problem | What to try |
|---|---|
| No head unit found | Check the ENET cable and the ignition. Then type the address yourself: `169.254.1.0` for EntryNav2, usually `169.254.199.99` for NBT and NBT EVO |
| Login failed | Check the root password. Leave it empty on an unlocked NBT EVO |
| Connection refused on port 22 | Try port 31, which the NBT unlock file opens. **Make SSH Permanent** on the **Open SSH Access** page opens port 22 |
| USB stick not accepted | Format it as FAT32 |

Still stuck? [Open an issue](https://github.com/koraykarcan/idrive-installer/issues/new/choose) and attach the file from **Save Head Unit Logs** on the page of your head unit, or from **Logs > Save Logs**. Look through it first: the app removes only the personal data that it knows.

## Development

```bash
npm install
npm run tauri dev
```

Tests:

```bash
npm run build && npm test
cd src-tauri && cargo test
```

All text on screen is in [`src/i18n.ts`](src/i18n.ts). Messages from the Rust side are in English, with Turkish and German versions in [`src/backendText.ts`](src/backendText.ts).

## Contributors

- **Koray Karcan** ([@koraykarcan](https://github.com/koraykarcan))
- **Oğuz Karcan** ([@oguzkarcan](https://github.com/oguzkarcan))

## Support

The app is free and open source, and no feature is behind a payment. If you would like to support its development:

- **GitHub Sponsors:** https://github.com/sponsors/koraykarcan
- **Ko-fi:** https://ko-fi.com/koraykarcan

## License

**GNU General Public License v3.0**, see [LICENSE](LICENSE) and [NOTICE.md](NOTICE.md). Head unit packages are not part of this repository. They are downloaded from their own GitHub releases and keep their own licenses.

This project is not affiliated with BMW AG, MINI or Apple Inc.
