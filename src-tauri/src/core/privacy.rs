//! Takes personal data out of texts that a user may share: the session log and the logs of a head unit.
//!
//! Users attach these files to public reports. The rules know what this app and the supported packages
//! write, and the shapes that personal data has (a VIN, a device address, a position). They cannot know
//! everything, so the app also asks the user to look through the file. In doubt a value is removed: a
//! hole in a log costs less than somebody's home address.
//!
//! The kinds of data follow the rules of valinet/nbt-aacp and kdrcoding/bmw-headunit-carplay. Some rules
//! and the idea to learn the names of phones first are from `desktop/internal/unit/redact.go` of
//! oguzkarcan/EntryNav2-CarPlay (© Oğuz Karcan, GPL-3.0), see NOTICE.md.

use regex::{Captures, Regex};
use std::io::Write;
use std::path::Path;
use std::sync::LazyLock;

/// In place of what was removed.
const GONE: &str = "<removed>";
const NAME: &str = "<name>";

/// Names of values that are secret or personal, whatever is in them.
const SECRETS: &str = r"ssid(?:\[\d+\])?|bssid|passwd|password|passphrase|psk|secret|auth_?key|link_?key|api_?key|token|pin_?code|setup_?code|device_?name|bt_?name|phone_?name|host_?name|friendly_?name|user_?name|peer_?name|menu_?title|contact|caller";

/// The ends of the UUIDs that name a Bluetooth service, by the Bluetooth SIG and by Apple.
const SERVICES: [&str; 2] = ["-0000-1000-8000-00805f9b34fb", "-deca-fade-deca-deafdecacafe"];

struct Rule {
    find: Regex,
    replace: Replace,
}

enum Replace {
    With(&'static str),
    /// Decides for each place; `None` keeps the text.
    If(fn(&Captures) -> Option<String>),
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a rule of this file")
}

fn with(pattern: &str, replacement: &'static str) -> Rule {
    Rule { find: regex(pattern), replace: Replace::With(replacement) }
}

fn when(pattern: &str, decide: fn(&Captures) -> Option<String>) -> Rule {
    Rule { find: regex(pattern), replace: Replace::If(decide) }
}

fn has_digit(text: &str) -> bool {
    text.bytes().any(|b| b.is_ascii_digit())
}

fn has_letter(text: &str) -> bool {
    text.bytes().any(|b| b.is_ascii_alphabetic())
}

/// Applied to every line, in this order.
static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    vec![
        // The folder of a user, also of another one than who runs this app.
        with(r#"(?i)([\\/](?:Users|home|Documents and Settings)[\\/]+)[^\\/\s"':;,)<>]+"#, "${1}<user>"),
        // A hex dump can hold any of the things below, and nobody sees it there. The text column follows it.
        with(
            r"(?i)\b(?:0x)?(?:[0-9a-f]{8}|[0-9a-f]{4}|[0-9a-f]{2})(?:[ \t,:]{1,3}(?:0x)?(?:[0-9a-f]{8}|[0-9a-f]{4}|[0-9a-f]{2})){7,}\b.*$",
            "<hex removed>",
        ),
        // Addresses of Bluetooth, Wi-Fi and network devices, also as BlueZ writes them.
        with(r"(?i)\bdev_(?:[0-9a-f]{2}_){5}[0-9a-f]{2}", "dev_<address removed>"),
        with(r"(?i)\b[0-9a-f]{1,2}(?::[0-9a-f]{1,2}){5,}\b", "<address removed>"),
        with(r"(?i)\b[0-9a-f]{2}(?:[- ][0-9a-f]{2}){5}\b", "<address removed>"),
        with(r"(?i)\b(mac|bssid|bdaddr|bt_?addr|hwaddr|ethaddr|device_?id|address|phone)(\W{1,4})[0-9a-f]{12}\b", "${1}${2}<address removed>"),
        // An IPv6 address holds the device address or is unique in the world.
        when(r"(?i)[0-9a-f]*:[0-9a-f]*:[0-9a-f:]*[0-9a-f:](?:%[a-z0-9_.-]+)?", |c| {
            let address = c[0].split('%').next().unwrap_or_default();
            // "from fe80::1:" has a colon that is not part of the address.
            let core = address.strip_suffix(':').filter(|a| !a.ends_with(':')).unwrap_or(address);
            let ip: std::net::Ipv6Addr = core.parse().ok()?;
            (!ip.is_loopback() && !ip.is_unspecified()).then(|| "<address removed>".into())
        }),
        // Ids: a UUID is the same in every car only when it names a Bluetooth service.
        when(r"(?i)\b[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}\b", |c| {
            (!SERVICES.iter().any(|end| c[0].to_ascii_lowercase().ends_with(end))).then(|| "<id removed>".into())
        }),
        with(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{16}\b", "<id removed>"),
        // Twelve digits without a letter are usually a time or a version.
        when(r"(?i)\b[0-9a-f]{12}\b", |c| {
            let service = SERVICES.iter().any(|end| end.ends_with(&c[0].to_ascii_lowercase()));
            (has_letter(&c[0]) && !service).then(|| "<address removed>".into())
        }),
        // Keys and ids of devices. A checksum of a file is no secret, and reports need it.
        when(r"(?i)((?:\b(?:sha-?256|md5|sha-?1|checksum)\W{1,4})?)\b([0-9a-f]{20,})\b", |c| {
            c[1].is_empty().then(|| "<id removed>".into())
        }),
        with(r"(?i)\b(key\W{1,3})[a-z0-9+/]{16,}=*", "${1}<removed>"),
        // VIN: with a label also its short form, without one by its shape, or by how BMW's VINs begin.
        when(r"(?i)\b(vin|fin|fahrgestell\w*|chassis(?:[ _-]?(?:no|number|nr))?)(\W{1,4})([a-z0-9]{5,17})\b", |c| {
            has_digit(&c[3]).then(|| format!("{}{}<VIN removed>", &c[1], &c[2]))
        }),
        when(r"\b[A-HJ-NPR-Z0-9]{17}\b", |c| {
            (has_digit(&c[0]) && has_letter(&c[0])).then(|| "<VIN removed>".into())
        }),
        with(
            r"(?i)\b(?:wba|wbs|wby|wbx|wb[0-9]|wmw|wmz|4us|5ux|5uj|5ym|3mw|3mf|sca|lbv|vba|x4x)[a-hj-npr-z0-9]{14}\b",
            "<VIN removed>",
        ),
        // The car's own name ends in the last five of its VIN.
        when(r"(?i)\b((?:BMW|MINI)[ _-]?)([a-hj-npr-z0-9]{5})\b", |c| {
            (c[2].bytes().filter(u8::is_ascii_digit).count() >= 3).then(|| format!("{}xxxxx", &c[1]))
        }),
        // Serial numbers. "SerialNumber=3" in a line of the kernel is only an index.
        when(
            r#"(?i)\b(serial(?:[ _-]?(?:number|no|nr))?|s/n|udid|unique ?device ?id|ecid|imei|imsi|iccid|msisdn|host ?id|device_?id|identity)("?\s*[=:#]?\s*"?)([0-9a-z][0-9a-z._:-]{4,})"#,
            |c| has_digit(&c[3]).then(|| format!("{}{}{GONE}", &c[1], &c[2])),
        ),
        with(r"(?i)\b(pair-(?:setup|verify)[^:]{0,12}: iPhone )[^\s,]+", "${1}<removed>"),
        // Phone numbers and mail addresses.
        with(r"(?i)\b(tel:)[+0-9(%][0-9 ().%+-]{2,}", "${1}<number removed>"),
        with(r"\+[1-9][\d ()-]{7,}\d", "<number removed>"),
        with(r"(?i)\b(dial(?:l?ing|led)?\W{1,3})\+?\d[\d ()-]{2,}\d", "${1}<number removed>"),
        with(r"(?i)[a-z0-9._%+-]+@[a-z0-9-]+(?:\.[a-z0-9-]+)*\.[a-z]{2,}\b", "<mail address removed>"),
        // Positions, and all of what a GPS receiver says.
        with(r"\$(?:G[A-Z]|P)[A-Z]{3,4},.*$", "<position removed>"),
        with(r#"(?i)\b(lat(?:itude)?|lon(?:gitude)?|lng)("?\s*[=:]?\s*"?)-?\d[\d.]{3,}"#, "${1}${2}<removed>"),
        with(r"-?\d{1,3}\.\d{4,}\s*[,;/ ]\s*-?\d{1,3}\.\d{4,}", "<position removed>"),
        with(r#"\d{1,3}\s*°[\d\s.,'"′″°]*[NSEWO]?"#, "<position removed>"),
        // Where somebody drives. A road can hold anything, so the rest of the line goes.
        with(
            r#"(?i)\b((?:[a-z]+_)*(?:road|street|destination|dest|city|town|poi|maneuver_description)(?:_name)?\s*[=:]\s*)[^\s"'].*$"#,
            "${1}<removed>",
        ),
        // The telephone and song lists of the instrument cluster.
        with(r"(?i)\b(list [0-9a-f]{1,2}: ).+$", "${1}<removed>"),
        // A value without quotes can have spaces: it ends at the next name= or at a separator.
        with(
            &format!(r#"(?i)\b((?:[a-z0-9]+_)*(?:{SECRETS})"?\s*[=:]\s*)[^"'\s][^,;)}}]*?(\s+[a-z_][a-z0-9_.]*=|[,;)}}]|$)"#),
            "${1}<removed>${2}",
        ),
        with(r"(?i)\b((?:password|passphrase|PIN) is )\S+", "${1}<removed>"),
        with(r"(?i)\b(PIN\b[^:=]{0,60}[:=]\s*)\d{4,}", "${1}<removed>"),
        // mDNS names a phone without quotes.
        with(r"(?i)\b(mdns: iPhone's )[^:]+:", "${1}<name>:"),
        with(r"[\p{L}\d]+['’]\p{L}{1,3}\s+(iPhone|iPad|Galaxy|Pixel|phone|Handy|telefon)", "<name> $1"),
        with(r"(?i)\b(iPhone|iPad|Galaxy|Handy|telefon) (?:von|van|de|di|da) \p{L}+", "$1 <name>"),
    ]
});

/// On a line with one of these words a text in quotes can be a name, a road, a song or a password.
static PERSONAL: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)ssid|pass|psk|\bpin\b|name|phone|ipad|bluetooth|\bbt|device|contact|call|dial|favou?rit|road|street|\bnav|next|arrow|route|destin|address|song|artist|title|album|station|track|access point|wi-?fi|mdns|wireless|text|message|sms|mail|user|announced",
    )
});

/// Names of phones and networks that stand in quotes, or in the line of carplayd that names a phone.
static NAMED: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    vec![
        regex(r#"device connected name="(.+)" model=""#),
        regex(
            r#"(?i)\b(?:iphone|ipad|phone|device|name|ssid|access point|wi-?fi|named|announced)["']?\s{0,2}[=:]?\s{0,2}["']([^"'<>]{4,64})["']"#,
        ),
    ]
});

/// Words that are no personal name, though a phone, a network or a program can have them as its name.
const NO_NAMES: [&str; 14] = [
    "iphone", "ipad", "phone", "android", "android auto", "carplay", "apple carplay", "apple", "bluetooth",
    "wifi", "wi-fi", "root", "user", "admin",
];

/// Removes personal data from texts that belong together.
pub struct Redactor {
    /// Values this app knows, longest first, and what stands for them.
    known: Vec<(String, &'static str)>,
}

impl Redactor {
    /// Knows the folder and the name of the user of this computer.
    pub fn new() -> Self {
        Self::for_user(dirs::home_dir().and_then(|home| home.to_str().map(str::to_string)))
    }

    fn for_user(home: Option<String>) -> Self {
        let mut known = Self { known: Vec::new() };
        if let Some(home) = home {
            let user = home.rsplit(['/', '\\']).next().unwrap_or_default().to_string();
            // As it stands in a message, and as Rust's `{:?}` and JSON write it on Windows.
            known.add(&home.replace('\\', "\\\\"), "~");
            known.add(&home.replace('\\', "/"), "~");
            known.add(&home, "~");
            known.add_name(&user, "<user>");
        }
        known
    }

    fn add(&mut self, value: &str, instead: &'static str) {
        // One letter or a "/" would tear every text apart.
        if value.trim().chars().count() < 2 || self.known.iter().any(|(v, _)| v == value) {
            return;
        }
        self.known.push((value.to_string(), instead));
        self.known.sort_by_key(|(v, _)| std::cmp::Reverse(v.len()));
    }

    fn add_name(&mut self, name: &str, instead: &'static str) {
        let name = name.trim();
        if name.chars().count() >= 3 && !NO_NAMES.contains(&name.to_lowercase().as_str()) {
            self.add(name, instead);
        }
    }

    /// The password of the head unit, which the app knows.
    pub fn add_secret(&mut self, secret: &str) {
        self.add(secret, GONE);
    }

    /// Collects the names of phones and networks, so that they also go where no rule sees them.
    pub fn learn(&mut self, text: &str) {
        for pattern in NAMED.iter() {
            for found in pattern.captures_iter(text) {
                let name = &found[1];
                // A path, a number or a setting of a package.
                if !name.starts_with('/') && name.chars().any(char::is_alphabetic) && !name.contains('=') {
                    self.add_name(name, NAME);
                }
            }
        }
    }

    pub fn clean(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            let body = line.trim_end_matches(['\n', '\r']);
            out.push_str(&self.clean_line(body));
            out.push_str(&line[body.len()..]);
        }
        out
    }

    fn clean_line(&self, line: &str) -> String {
        let mut line = line.to_string();
        for (value, instead) in &self.known {
            if line.contains(value.as_str()) {
                line = replace_word(&line, value, instead);
            }
        }
        for rule in RULES.iter() {
            let new = match &rule.replace {
                Replace::With(text) => rule.find.replace_all(&line, *text),
                Replace::If(decide) => {
                    rule.find.replace_all(&line, |c: &Captures| decide(c).unwrap_or_else(|| c[0].to_string()))
                }
            };
            if let std::borrow::Cow::Owned(new) = new {
                line = new;
            }
        }
        if PERSONAL.is_match(&line) {
            line = without_quoted(&line, '"');
            line = without_quoted(&line, '\'');
        }
        line
    }
}

/// A link would lead somewhere else than the user was shown.
pub fn refuse_link(path: &Path) -> Result<(), String> {
    if std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(format!("Refused saving logs through symlink: {}", path.display()));
    }
    Ok(())
}

/// Writes a cleaned text or archive to the place the user chose, and leaves no half file behind.
pub fn write_shared_file(path: &Path, content: &[u8]) -> Result<(), String> {
    let shown = path.display();
    refuse_link(path)?;
    let failed = |e: std::io::Error| format!("Failed to save logs to {shown}: {e}");
    let mut file = std::fs::File::create(path).map_err(failed)?;
    if let Err(e) = file.write_all(content).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(failed(e));
    }
    Ok(())
}

/// Replaces `value` where it is not a part of a longer word: a user called "bmw" must not cut "bmwx".
fn replace_word(text: &str, value: &str, instead: &str) -> String {
    let joins = |edge: Option<char>, outside: Option<char>| {
        edge.is_some_and(char::is_alphanumeric) && outside.is_some_and(char::is_alphanumeric)
    };
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(value) {
        let after = &rest[at + value.len()..];
        let before = rest[..at].chars().next_back().or_else(|| out.chars().next_back());
        out.push_str(&rest[..at]);
        // A long value is no accident: a password goes even if something is written directly next to it.
        let part_of_a_word = value.chars().count() < 8
            && (joins(value.chars().next(), before) || joins(value.chars().next_back(), after.chars().next()));
        out.push_str(if part_of_a_word { value } else { instead });
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Removes everything from the first to the last quote of a line: a name can have quotes itself.
/// Paths, short numbers and what a rule has already replaced stay.
fn without_quoted(line: &str, quote: char) -> String {
    let is_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    // An apostrophe stands in a word; a quote opens before a word or closes after it.
    let quotes: Vec<usize> = line.match_indices(quote).map(|(at, _)| at).collect();
    let opens = |at: &usize| !is_word(line[..*at].chars().next_back());
    let closes = |at: &usize| !is_word(line[at + 1..].chars().next());
    let harmless = |inside: &str| {
        inside.is_empty()
            || (inside.starts_with('/') && !inside.contains(' '))
            || (inside.len() <= 3 && inside.bytes().all(|b| b.is_ascii_digit()))
            || matches!(inside, GONE | NAME | "<user>")
    };
    let mut from = 0;
    while let Some(open) = quotes.iter().copied().find(|at| *at >= from && opens(at)) {
        match quotes.iter().copied().find(|at| *at > open && closes(at)) {
            Some(close) if harmless(&line[open + 1..close]) => from = close + 1,
            Some(_) => {
                let last = quotes.iter().copied().rfind(closes).unwrap_or(line.len());
                return format!("{}{GONE}{}", &line[..=open], &line[last..]);
            }
            // A line that was cut has no closing quote.
            None if harmless(&line[open + 1..]) => break,
            None => return format!("{}{GONE}", &line[..=open]),
        }
    }
    line.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(text: &str) -> String {
        Redactor::for_user(None).clean(text)
    }

    /// `(text, what must be gone)`: the invented personal data in lines that packages and this app write.
    #[test]
    fn personal_data_is_removed() {
        for (line, private) in [
            // Vehicle
            ("Found head unit, VIN WBA1C31000V123456 at 169.254.199.99", "123456"),
            ("vin=wba1c31000v123456;", "123456"),
            ("VIN: V123456", "V123456"),
            ("\"vin\":\"V123456\"", "V123456"),
            ("part WTEST000000012345 ok", "12345"),
            ("bluetooth: BMW 54321 visible", "54321"),
            ("DIRECT-xy-BMW 54321", "54321"),
            // Device addresses
            ("joined mac=12:34:56:ab:cd:ef.", "ab:cd"),
            ("wireless: iPhone 12-34-56-AB-CD-EF over Bluetooth", "AB-CD"),
            ("usb: NCM MAC address 123456abcdef", "123456abcdef"),
            ("usb: NCM MAC address 123456789012", "123456789012"),
            ("tick bt/123456abcdef.on", "123456abcdef"),
            ("/org/bluez/hci0/dev_12_34_56_AB_CD_EF", "AB_CD"),
            ("address fe80::1034:56ff:feab:cdef%en0", "cdef"),
            // Phones and networks
            ("wifi: access point \"Bobs net\" up on channel 40, BSSID 12:34:56:ab:cd:ef", "Bobs"),
            ("ssid=\"Bob \"home\" net\" ch=36", "home"),
            ("[Wireless] CarPlay AP config: ssid='Bobs net' passphrase=hunter22 bssid='12:34:56:ab:cd:ef' security=3", "hunter22"),
            ("[Wireless] CarPlay AP config: ssid='Bobs net' passphrase=hunter22 bssid='12:34:56:ab:cd:ef' security=3", "Bobs"),
            ("[Wireless] Wi-Fi Direct AP: passphrase from /x/wfd: 'hunter22' (decoded, 8 chars", "hunter22"),
            ("[Wireless] Wi-Fi Direct WPS PIN from /x/wfd: 12345670 (WPS", "12345670"),
            ("ssid=Bobs home net channel=6", "home net"),
            ("wpa_passphrase=hunter22", "hunter22"),
            ("\"password\": \"hunter 22\"", "hunter"),
            ("{ name: \"Bob's 16\", model: \"iPhone17,3\" }", "Bob"),
            ("airplay: iPhone \"Bob\" (iPhone17,3)", "Bob"),
            ("device connected name=\"Bob's \"big\" phone\" model=\"iPhone15,3\"", "big"),
            ("[BluetoothManager] SDK: phone 'Bob S24' 12:34:56:ab:cd:ef is connected over Bluetooth", "Bob"),
            ("mdns: iPhone's Bobs-iPhone.local: AirPlay port 7000, 10.0.0.2", "Bobs"),
            ("connected to Bob's iPhone now", "Bob"),
            ("iPhone von Bob gefunden", "Bob"),
            ("device_name: Bob phone, ok", "Bob"),
            // Contacts and numbers
            ("[Cluster] favourites (opened), list 0C: Bob | 0700900123; focus 2", "Bob"),
            ("[Cluster] favourites (opened), list 0C: Bob | 0700900123; focus 2", "0700900123"),
            ("[Cluster] to the iPhone: dial 0700 900 123", "0700"),
            ("open tel:0700%20900-123", "900-123"),
            ("ring +44 7009 001234 now", "001234"),
            ("mail bob@example.org", "bob"),
            // Places
            ("[NAV] msg 0x8006 status=1 type=3 angle=0 dist=80m '80' road='Chemin d'en Haut'", "Chemin"),
            ("[NAV] msg 0x8006 status=1 type=3 angle=0 dist=80m '80' road='Chemin d'en Haut'", "Haut"),
            ("9.1 [cluster] big arrow: type 2 (90 m), next: type 4 'Lindenweg'", "Linden"),
            ("current_road=Lindenweg 4, Bonn", "Bonn"),
            ("destination: Lindenweg 4, Bonn", "Bonn"),
            ("lat=51.500729 lon=-0.124625", "500729"),
            ("lat=51.500729 lon=-0.124625", "124625"),
            ("{\"latitude\": 51.500729, \"longitude\": -0.124625}", "124625"),
            ("position 51.500729, -0.124625", "51.5"),
            ("sentence $GPRMC,1,A,5130.04,N", "5130"),
            ("$PASCD,1,2,3", ",3"),
            ("51°30'02.6\"N", "30'02"),
            // Serial numbers, ids and keys
            ("Serial Number: AB12CD34", "AB12CD34"),
            ("UDID 00008110-001234567890ABCD", "ABCD"),
            ("usb id 0123456789abcdef0123456789abcdef01234567", "4567"),
            ("lockdown: HostID 01234567-89AB-CDEF-0123-456789ABCDEF", "89AB"),
            ("airplay: identity 77aa1100ff, key 00ff", "77aa"),
            ("pair-verify done: iPhone 77AA-1, control", "77AA"),
            ("link key: 00112233445566778899aabbccddeeff", "ccdd"),
            ("payload 42 6f 62 27 73 20 70 68 6f 6e 65 |Bob's phone|", "Bob"),
            ("payload 42 6f 62 27 73 20 70 68 6f 6e 65 |Bob's phone|", "42 6f"),
            // The computer
            ("Saved to /Users/bob/Desktop/x.log", "bob"),
            (r"Saved to C:\Users\bob\Desktop\x.log", "bob"),
            ("Saved to /home/bob/x.log", "bob"),
        ] {
            let cleaned = clean(line);
            assert!(!cleaned.contains(private), "{private:?} is still in {cleaned:?}");
            assert!(cleaned.contains('<') || cleaned.contains("xxxxx"), "{cleaned:?}");
            // Cleaning it again finds nothing new to break.
            assert_eq!(clean(&cleaned), cleaned);
        }
    }

    #[test]
    fn what_a_report_needs_stays() {
        for line in [
            "[NAV] type=3 '80' road=''",
            "1.5 0142->2020 CA/00 len=4: 12 34 56 ab",
            "version 2026.12.25.154-0d6c4616 (slot-a)",
            "Release tag 'v2026.12.14' has no asset",
            "NBT_O16255A",
            "part BMW NAVIG",
            "ip=192.168.7.2, gateway 169.254.199.99",
            "wifi: a passphrase was made",
            "cksum 4294967295 1186884",
            "lat=3.2 ms",
            "2026-12-29 12:34:56 state=running phone=1 session=4 reboot=0 kind=carplay",
            "Archive pkg.zip (12345678 bytes, sha256=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef)",
            "Head unit SSH key SHA256:ccBSjAKu0zGcw8z2GuJpODkfbHkHFg+6hJRdU9HjB2Q",
            "New USB device found, SerialNumber=3",
            "native_service started pid=123456",
            "[AASession] rotary -> phone: key=19 delta=1 (sent)",
            "uuid 0000110a-0000-1000-8000-00805f9b34fb",
            "Cannot read '/var/opt/hmi/data/rw/name.txt'",
            "\r",
            "",
        ] {
            assert_eq!(clean(line), line);
        }
        assert_eq!(clean("a\r\nssid=x\r\n\nb"), "a\r\nssid=<removed>\r\n\nb");
    }

    #[test]
    fn what_the_app_knows_goes_everywhere() {
        let mut redactor = Redactor::for_user(Some("/Users/bob".into()));
        redactor.add_secret("s3cret");
        redactor.add_secret("");
        assert_eq!(
            redactor.clean("bob saved /Users/bob/a.log with s3cret; bobsled"),
            "<user> saved ~/a.log with <removed>; bobsled"
        );
        let windows = Redactor::for_user(Some(r"C:\Users\Bob Miller".into()));
        for path in [r"C:\Users\Bob Miller\a.zip", r"C:\\Users\\Bob Miller\\a.zip", "C:/Users/Bob Miller/a.zip"] {
            let cleaned = windows.clean(path);
            assert!(!cleaned.contains("Bob") && !cleaned.contains("Miller"), "{cleaned}");
        }
        // The account of the head unit is in every log and says nothing.
        assert_eq!(Redactor::for_user(Some("/home/root".into())).clean("as root"), "as root");
    }

    #[test]
    fn a_name_seen_once_goes_from_every_text() {
        let mut redactor = Redactor::for_user(None);
        redactor.learn("airplay: iPhone \"Kermit\" (iPhone17,3)\nssid='Froschteich' ch=6\nname=\"iPhone\"\nname='/x/y'");
        let cleaned = redactor.clean("x Kermit y Froschteich iPhone /x/y Kermits");
        assert_eq!(cleaned, "x <name> y <name> iPhone /x/y Kermits");
    }
}
