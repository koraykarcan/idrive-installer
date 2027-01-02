# Third-Party Notices & Credits

`idrive-installer` is licensed under the **GNU General Public License v3.0 (GPL-3.0)**.
It is a cross-platform desktop installer derived from and inspired by
[`kdrcoding/bmw-headunit-carplay`](https://github.com/kdrcoding/bmw-headunit-carplay) (GPL-3.0)
and [`oguzkarcan/EntryNav2-CarPlay`](https://github.com/oguzkarcan/EntryNav2-CarPlay) (GPL-3.0).

This application does **not** bundle the third-party head unit packages below; it downloads
official releases directly from their upstream GitHub repositories on demand and verifies
their SHA-256 digests before installation if upstream publishes them. Each package remains under its own license.

## Supported Head Unit Projects

- **NBT CarPlay & Android Auto**: JayJay3071, Valentin Radu (`valinet`), and nanaisu —
  <https://github.com/JayJay3071/nbt-android-auto> and <https://github.com/valinet/nbt-aacp>
  - Licensed under PolyForm Noncommercial License 1.0.0 / GPL-3.0 (see upstream `LICENSE.md`).
  - Required Notice: `Copyright (c) 2026 Valentin Radu <valentin.radu@valinet.ro>`
  - Source for Valentin Radu's GPL-3.0-only contributions is available at
    <https://github.com/JayJay3071/nbt-android-auto> and <https://github.com/valinet/nbt-aacp>.
- **EntryNav2 Apple CarPlay**: Oğuz Karcan (`oguzkarcan`) —
  <https://github.com/oguzkarcan/EntryNav2-CarPlay>
  - Licensed under GPL-3.0 or later; some files are under PolyForm Noncommercial License 1.0.0.
- **EntryNav2 Android Auto**: Jiraiya43 —
  <https://github.com/Jiraiya43/EntryNav2-Android-Auto>
  - Licensed under PolyForm Noncommercial License 1.0.0, © 2026 Jiraiya43.
- **NBT EVO CarPlay Advanced Settings**: st1ng —
  <https://github.com/st1ng/nbtevo-carplay-advanced>
  - Licensed under PolyForm Noncommercial License 1.0.0.
- **NBT EVO Android Auto (NBT-AAD)**: nanaisu / Sq00ky —
  <https://github.com/Sq00ky/Supra-iDrive6-Android-Auto>
  - Required Notice: `Copyright (c) 2026 nanaisu - NBT-AAD (https://github.com/Sq00ky/Supra-iDrive6-Android-Auto)`
  - Licensed under PolyForm Noncommercial License 1.0.0.
- **NBT EVO iDrive 4 CarPlay & Android Auto**: Kordoff @ Cars Done —
  <https://github.com/cars-done/NBT-EVO-ID4-AACP>
  - Licensed under PolyForm Noncommercial License 1.0.0; the CarPlay program, the program for USB Wi-Fi adapters,
    the cluster code and the installer are under GPL-3.0-only (see upstream `NOTICE.md`,
    which also has the Required Notices of the projects it builds on: nanaisu, Valentin Radu, Rainer Tok and
    JayJay3071).
  - `src-tauri/src/units/nbtevo_id4.rs` follows the steps, paths and lists of its `installer/headunit.py`
    (© 2026 Kordoff @ Cars Done, GPL-3.0-only), written anew in Rust in December 2026.
- **CIC HIGH Android Auto (AAPlugin)**: josemalm32 —
  <https://github.com/josemalm32/bmw-cic-androidauto>
  - Licensed under PolyForm Noncommercial License 1.0.0.
- **CIC HIGH Apple CarPlay (CPPlugin)**: bmw-cic-mmi contributors —
  <https://github.com/wdijahah/bmw-cic-mmi>
  - The repository has no license for the whole project. CPPlugin (`cpl/`) is under GPL-3.0; parts of it
    and the Android Auto code (`aa/`) are under PolyForm Noncommercial License 1.0.0. The Realtek firmware
    has its own license.

## Bundled Scripts

These shell scripts are part of this application. It sends them to an EntryNav2 head unit and runs
them there. They come from [`oguzkarcan/EntryNav2-CarPlay`](https://github.com/oguzkarcan/EntryNav2-CarPlay)
(© Oğuz Karcan, GPL-3.0) and were changed for `idrive-installer` in December 2026. They are in
`src-tauri/src/units/entrynav2_scripts/`.

| Script | Source in EntryNav2-CarPlay |
|---|---|
| `common.sh`, `dryrun.sh`, `job.sh`, `launch.sh`, `poll.sh`, `stage.sh` (was `space.sh`) | `desktop/internal/unit/scripts/` |
| `uninstall.sh` | `deploy/uninstall.sh` in the release archive v0.4.3 |

Changes:

- `common.sh`: the lock is a file that its owner keeps open, so it ends with its owner; a process that
  ends while its command line is read is no job.
- `launch.sh`: reads the job from the staging folder and checks its length and checksum; leaves the
  process group of the login before it starts anything; waits for the answer of the job.
- `stage.sh`: makes the staging folder for root only, with the number of its operation, never while a
  job runs, and counts the space on each partition.
- `job.sh`: takes the lock itself and runs only with the staging folder of its own operation; also
  copies and removes Android Auto; removes every changed file before it puts the old version back;
  leaves no private copies after an unexpected end; does not follow links among the settings, and refuses
  links, pipes and devices as data folder or package folder (CarPlay and Android Auto), as backup folder
  and in it;
  installs CarPlay only if `carplay.conf` is a file or missing; refuses to install if a link or a folder has
  the name of a file of the package or a file the name of a folder; accepts a release or head unit without
  the systemd unit or the udev rule; no `mount` or `udevadm` in tests.
- `dryrun.sh`: reports its end.
- `dryrun.sh`, `job.sh`: use the bundled `uninstall.sh` in place of the copy on the head unit.
- `uninstall.sh`: refuses paths in the manifest that `install.sh` cannot have written, and backup files,
  records and data or backup folders that are links; refuses to put a file back if its folder is no folder;
  removes the manifest before the backup files; leaves a folder that has the name of a file of CarPlay.

`unstage.sh` and the scripts in `tests/` belong to `idrive-installer`.

## Redaction Rules

`src-tauri/src/core/privacy.rs` takes personal data out of the logs that a user saves to share. Some of
its patterns, and the idea to learn the names of phones from the logs first, come from
`desktop/internal/unit/redact.go` of
[`oguzkarcan/EntryNav2-CarPlay`](https://github.com/oguzkarcan/EntryNav2-CarPlay) (© Oğuz Karcan, GPL-3.0),
changed in December 2026. The list of the kinds of data follows
[`valinet/nbt-aacp`](https://github.com/valinet/nbt-aacp) and
[`kdrcoding/bmw-headunit-carplay`](https://github.com/kdrcoding/bmw-headunit-carplay); no code of them is in it.

## NBT Tools

`src-tauri/src/units/nbt_ssh.rs` (permanent SSH and the fix for the BMW online services) and the emergency USB stick
in `src-tauri/src/units/nbt.rs` follow `src/sshopen.rs` of
[`kdrcoding/bmw-headunit-carplay`](https://github.com/kdrcoding/bmw-headunit-carplay) (GPL-3.0-only), changed in
December 2026.

## External SSH Unlock Tools (Downloaded on Demand, Not Bundled)

- **Bavarian SSH Client**: <https://ssh.bavarian-aa.uk/> (Freeware, non-commercial; opens temporary SSH on NBT EVO until reboot).
- **NBT-Evo SSH Unlocker**: Xayanix — <https://github.com/Xayanix/nbt-evo-ssh-unlocker> (NBT EVO `007.xxx` software family only). Its repository states no license.
- **HU Tool NBT-SSH (`NBT_SSH.BIN`)**: Not bundled. Users who have obtained `NBT_SSH.BIN` from HU Tool may select their local file to write it to a FAT32 USB stick.

## Extra Apps by Others (Downloaded on Demand, Not Bundled)

- **iDriveDeck**: <https://github.com/inotbarnacle/iDriveDeck> (© 2026 the iDriveDeck copyright holders). Its parts
  have different licenses:
  - The project's own material up to revision `06931b4`, which is release 0.8.1, is under the MIT License.
  - New material after that revision is under the project's `LICENSE.md`: official builds may be downloaded, installed
    and run for personal use, and all other rights are reserved.
  - CarPlayDeck comes from
    [`st1ng/nbtevo-carplay-advanced`](https://github.com/st1ng/nbtevo-carplay-advanced) and, for EntryNav2, from
    [`cerary/mini-entrynav2-carplay-hud`](https://github.com/cerary/mini-entrynav2-carplay-hud). Both are under the
    PolyForm Noncommercial License 1.0.0.
  - Other third-party parts keep their own terms.

  This app downloads the official installer from that project's GitHub releases when the user asks for it, and opens
  it. No code, image, package or payload of iDriveDeck is in this repository.

## Trademarks

BMW, MINI, iDrive, Apple, CarPlay, and Android Auto are trademarks of their respective owners.
This project is independent and not affiliated with or endorsed by BMW AG, Apple Inc., or Google LLC.
