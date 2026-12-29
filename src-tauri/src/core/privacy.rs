//! Takes personal data out of texts that a user may share: the session log and the logs of a head unit.
//!
//! Users attach these files to public reports. The rules know what this app and the supported packages
//! write, and the shapes that personal data has (a VIN, a device address, a position). They cannot know
//! everything, so the app also asks the user to look through the file. In doubt a value is removed: a
//! hole in a log costs less than somebody's home address.
//!
//! In this order:
//! 1. Colours and other terminal commands go, also in the form in which the session log shows them. In the
//!    middle of a word they would hide it from everything below.
//! 2. Names and secrets that are known go everywhere.
//! 3. A value goes when the name in front of it is a sensitive one (`TERMS`), whatever the value looks like.
//! 4. What shows by its shape goes without a name in front of it (`RULES`, `without_ids`).
//! 5. Texts in quotes go on lines that are about people, phones, networks or roads.
//!
//! The kinds of data follow the rules of valinet/nbt-aacp and kdrcoding/bmw-headunit-carplay. Some rules
//! and the idea to learn the names of phones first are from `desktop/internal/unit/redact.go` of
//! oguzkarcan/EntryNav2-CarPlay (© Oğuz Karcan, GPL-3.0), see NOTICE.md.

use regex::{Captures, Regex};
use std::borrow::Cow;
use std::io::Write;
use std::ops::Range;
use std::path::Path;
use std::sync::LazyLock;

/// In place of what was removed.
const GONE: &str = "<removed>";
const NAME: &str = "<name>";
/// No line of a log is longer. The rules would take too long for it.
const MAX_LINE_BYTES: usize = 64 * 1024;

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a rule of this file")
}

// ---------------------------------------------------------------------------------------------------------
// 1. Terminal commands

/// Control characters as `printable` of the logger writes them.
static ESCAPED: LazyLock<Regex> = LazyLock::new(|| regex(r"\\u\{([0-9a-f]{1,2})\}"));
/// The escape character as programs write it, in front of a colour.
static ESCAPE_AS_TEXT: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)(?:\\(?:x1b|0?33|e|u001b)|\^\[)\["));
/// Colours and other commands (CSI), titles and other texts for the terminal (OSC, DCS, SOS, PM, APC), and the
/// short ones. A text without an end goes up to the end of its line.
static TERMINAL: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?x)
        (?: \x1b\[ | \x{9b} ) [0-?]* [\ -/]* [@-~]?
        | (?: \x1b[\]PX^_] | [\x{90}\x{98}\x{9d}\x{9e}\x{9f}] ) [^\n\x07\x1b\x{9c}]* (?: \x07 | \x1b\\ | \x{9c} )?
        | \x1b [\ -/]* [0-~]?",
    )
});

/// The text without colours and other terminal commands. Other control characters are there again as
/// themselves, so that a word ends at them. Only for texts that `Redactor::clean` returns to a safe form.
pub fn without_terminal_commands(text: &str) -> String {
    let text = ESCAPED.replace_all(text, |c: &Captures| {
        match u32::from_str_radix(&c[1], 16).ok().and_then(char::from_u32) {
            Some(control) if control.is_control() && control != '\n' => control.to_string(),
            _ => c[0].to_string(),
        }
    });
    let text = ESCAPE_AS_TEXT.replace_all(&text, "\x1b[");
    TERMINAL.replace_all(&text, "").into_owned()
}

/// A terminal obeys control characters when it shows the text. Tabs and the ends of lines stay.
pub fn printable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\n' | '\t' => out.push(c),
            '\r' if matches!(chars.peek(), None | Some('\n')) => out.push(c),
            // Always like this: `\r` could also be the start of a name in a Windows path.
            c if c.is_control() => out.extend(c.escape_unicode()),
            c => out.push(c),
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------
// 3. Values with a sensitive name

/// How a value ends that has no quotes, and when it may stay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Any text: up to the next ` name=` or the end of the line.
    Text,
    /// The same, but a number of up to 4 digits is only a count or an index.
    TextOrCount,
    /// The same for a place, but an IP address or a path is none.
    Place,
    /// Something without spaces, or groups of digits.
    Code,
    /// The same, but a number of up to 4 digits is only a count or an index.
    CodeOrCount,
    /// A position on the earth. A time ("lat=3.2 ms") is none.
    Position,
    /// The name of an account. That of the head unit is the same everywhere.
    User,
    /// The word says little: only a value that looks personal goes.
    Weak,
}

/// Sensitive names, in small letters and without what joins their words: `link_key`, `linkKey`, `LINK-KEY`
/// and "Link key" are all "linkkey". Other words can stand before and after them: `bt.link_key_2`.
const TERMS: &[(Kind, &str)] = &[
    // Secrets
    (Kind::Text, "password passwd pwd passphrase passwort kennwort passkey passcode psk pskkey presharedkey"),
    (Kind::Text, "secret token credential credentials cookie bearer authorization jwt"),
    (Kind::Text, "authkey linkkey apikey privatekey publickey sharedkey secretkey accesskey sessionkey pairingkey pairkey"),
    (Kind::Text, "encryptionkey masterkey networkkey wepkey wifikey wpakey aeskey ltk irk csrk"),
    (Kind::Text, "pin pincode wpspin setupcode paircode pairingcode accesscode verificationcode confirmationcode"),
    (Kind::TextOrCount, "pass"),
    // Networks and devices
    (Kind::Text, "ssid essid networkname wifiname apname accesspoint accesspointname hotspotname"),
    (Kind::Text, "devicename btname bluetoothname phonename hostname friendlyname peername displayname remotename localname"),
    (Kind::Code, "mac macaddr macaddress btmac bssid bdaddr bdaddress btaddr btaddress hwaddr ethaddr lladdr"),
    (Kind::CodeOrCount, "serial serialnumber serialno serialnr sn udid ecid imei meid imsi iccid deviceid hostid"),
    (Kind::CodeOrCount, "uniquedeviceid identity"),
    // The car
    (Kind::Code, "vin bmwvin vinnumber fahrgestellnummer fahrgestellnr chassisnumber chassisno chassisnr"),
    // People
    (Kind::Text, "username fullname firstname lastname surname nickname personname owner ownername account accountname"),
    (Kind::Text, "appleid email emailaddress mailaddress"),
    (Kind::User, "user login"),
    (Kind::Text, "phonenumber phoneno phonenr telephone telephonenumber telephoneno tel telno telnr mobile mobilenumber"),
    (Kind::Text, "msisdn telefonnummer rufnummer handynummer incomingnumber outgoingnumber remotenumber subscribernumber"),
    (Kind::Text, "caller callerid callernumber callername callee calleeid callednumber dialednumber dialledno diallednumber"),
    (Kind::Text, "contact contactname contactnumber sender recipient"),
    (Kind::TextOrCount, "call callfrom callto calling dial dialed dialled dialing dialling favourite favorite"),
    (Kind::Weak, "phone telefon number address addr adresse"),
    // Places
    (Kind::Position, "lat latitude lon lng longitude"),
    (Kind::TextOrCount, "gps gnss coordinate coordinates coords geo waypoint"),
    (Kind::Place, "road roadname street streetname strasse straße destination destinationname dest city cityname town"),
    (Kind::Place, "village poi poiname location postcode postalcode plz homeaddress workaddress junction"),
    (Kind::Place, "maneuverdescription manoeuvredescription maneuvertext"),
    // Music and menus
    (Kind::TextOrCount, "title menutitle song songtitle artist album trackname"),
];

/// These also count in the middle of a word: `wifipassword`, `homessid`.
const ALWAYS: [&str; 7] = ["password", "passwd", "passphrase", "passwort", "kennwort", "passkey", "ssid"];

static KINDS: LazyLock<std::collections::HashMap<&'static str, Kind>> = LazyLock::new(|| {
    TERMS.iter().flat_map(|(kind, names)| names.split(' ').map(|name| (name, *kind))).collect()
});

/// The words of a name in small letters: "wifiSSID_2g" is "wifi", "ssid", "2" and "g".
fn words_of(name: &str) -> Vec<String> {
    let name = name.replace("iPhone", "iphone").replace("iPad", "ipad");
    let chars: Vec<char> = name.chars().collect();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    for (n, &c) in chars.iter().enumerate() {
        let before = n.checked_sub(1).map(|n| chars[n]);
        let starts = before.is_some_and(|b| {
            (b.is_lowercase() && c.is_uppercase())
                || (b.is_numeric() != c.is_numeric())
                // The last capital letter of "SSIDName" belongs to the next word.
                || (b.is_uppercase() && c.is_uppercase() && chars.get(n + 1).is_some_and(|next| next.is_lowercase()))
        });
        if (starts || !c.is_alphanumeric()) && !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// Whether a name with these words is a sensitive one. The longest match counts: `phone_number` says more
/// than `phone`.
fn kind_of(words: &[String]) -> Option<Kind> {
    for length in (1..=words.len().min(4)).rev() {
        let mut kinds: Vec<Kind> =
            words.windows(length).filter_map(|some| KINDS.get(some.concat().as_str()).copied()).collect();
        // `user_password`, `phone_ssid`: the strict one counts.
        kinds.sort_by_key(|kind| match kind {
            Kind::Text => 0,
            Kind::Weak => 2,
            _ => 1,
        });
        if let Some(kind) = kinds.first() {
            return Some(*kind);
        }
    }
    let joined = words.concat();
    if ALWAYS.iter().any(|name| joined.contains(name)) {
        return Some(Kind::Text);
    }
    // Any other key: see `may_stay`.
    (words.last().is_some_and(|word| word == "key")).then_some(Kind::Weak)
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.')
}

/// What stands in front of `=` or `:`, if it is a sensitive name. It can have quotes, an index and a remark in
/// brackets. In a sentence the last words count: "Link key: 00".
fn sensitive_name(before: &str) -> Option<(Kind, Vec<String>)> {
    let mut rest = before.trim_end();
    for (open, close, most) in [('(', ')', 24), ('[', ']', 12)] {
        if let Some(inside) = rest.strip_suffix(close) {
            if let Some(at) = inside.rfind(open).filter(|at| inside.len() - at <= most) {
                rest = rest[..at].trim_end();
            }
        }
    }
    rest = rest.trim_end_matches(['"', '\'', '`', '\\']);
    let mut sentence: Vec<String> = Vec::new();
    let mut found = None;
    for n in 0..3 {
        let name = &rest[rest.trim_end_matches(is_name_char).len()..];
        if name.is_empty() || name.len() > 80 {
            break;
        }
        rest = &rest[..rest.len() - name.len()];
        // `\nssid=` in a text that a program has escaped.
        let escaped = rest.ends_with('\\') && name.starts_with(['n', 'r', 't']);
        for name in std::iter::once(name).chain(escaped.then(|| &name[1..])) {
            let mut words = words_of(name);
            if n == 0 {
                if let Some(kind) = kind_of(&words) {
                    found.get_or_insert((kind, words.clone()));
                }
            } else {
                // More words must make one name together, up to the last one.
                words.extend(sentence.iter().cloned());
                if let Some(kind) = KINDS.get(words.concat().as_str()) {
                    found = Some((*kind, words.clone()));
                }
            }
        }
        sentence.splice(0..0, words_of(name));
        let Some(shorter) = rest.strip_suffix(' ') else { break };
        rest = shorter;
    }
    found
}

/// The start of the next value: only ` name=x` is clear enough in a line that somebody else wrote.
static NEXT_NAME: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"\s+["']?[A-Za-z_][A-Za-z0-9_.\-]{0,60}(?:\[\w{0,12}\])?["']?=[^=\s]"#));

/// What follows a quote that really ends a value.
static AFTER_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    regex(r#"^(?:\s*[,;.]?\s*$|\s*[)}\]>]|\s*[,;&|]?\s*(?:\\*["'])?[A-Za-z_][A-Za-z0-9_.\- ]{0,60}(?:\\*["'])?\s*[=:])"#)
});

/// Where the value is that starts in `text` right after its `=` or `:`. Without the quotes around it.
fn value_in(text: &str, kind: Kind) -> Option<Range<usize>> {
    if NEXT_NAME.find(text).is_some_and(|next| next.start() == 0) {
        return None;
    }
    let from = text.len() - text.trim_start().len();
    let value = &text[from..];
    let next_name = || NEXT_NAME.find(value).map_or(value.trim_end().len(), |next| next.start());

    let slashes = value.len() - value.trim_start_matches('\\').len();
    if let Some(quote) = value[slashes..].chars().next().filter(|c| matches!(c, '"' | '\'' | '`')) {
        let start = slashes + 1;
        // A quote in the value has more backslashes than those around it.
        let ends: Vec<usize> = value
            .match_indices(quote)
            .map(|(at, _)| at)
            .filter(|&at| at >= start && value[..at].len() - value[..at].trim_end_matches('\\').len() == slashes)
            .collect();
        let clear = ends.iter().find(|&&at| AFTER_VALUE.is_match(&value[at + 1..]));
        // Without a clear end the last quote counts: a name can have quotes itself.
        let end = clear.or(ends.last().filter(|&&at| !value[at + 1..].starts_with(is_name_char)));
        // A line that was cut has no closing quote.
        let end = end.map_or(value.trim_end().len(), |at| at - slashes);
        return (end > start).then_some(from + start..from + end);
    }

    // A list or a group: all of it.
    if let Some((open, close)) = [('[', ']'), ('{', '}')].into_iter().find(|(open, _)| value.starts_with(*open)) {
        let mut depth = 0;
        for (at, c) in value.char_indices() {
            depth += (c == open) as i32 - (c == close) as i32;
            if depth == 0 {
                return (at > 1).then_some(from + 1..from + at);
            }
        }
        return Some(from + 1..from + value.trim_end().len()).filter(|inside| !inside.is_empty());
    }

    let end = match kind {
        Kind::Code | Kind::CodeOrCount | Kind::Position | Kind::User => {
            let limit = next_name();
            let mut end = 0;
            for word in value[..limit].split_inclusive(char::is_whitespace) {
                let bare = word.trim();
                // "00 11 22" and "WBA 1C31": the groups of one code.
                let group = kind != Kind::User
                    && bare.len() <= 17
                    && bare.contains(|c: char| c.is_ascii_digit())
                    && bare.chars().all(|c| !c.is_lowercase() || c.is_ascii_hexdigit());
                if end > 0 && !group {
                    break;
                }
                end += word.len();
            }
            value[..end].trim_end().trim_end_matches([',', ';', ')', '}', ']']).len()
        }
        _ => next_name(),
    };
    (end > 0).then_some(from..from + end)
}

/// A value that is only what an earlier rule left, or a mask.
static REMOVED: LazyLock<Regex> = LazyLock::new(|| regex(r#"^(?:<[a-z][A-Za-z ]*>|x{5}|[\s.,;:(){}\[\]'"*-])*$"#));

/// Words that say that there is no value.
const NO_VALUE: [&str; 16] = [
    "none", "null", "(null)", "nil", "true", "false", "yes", "no", "empty", "(empty)", "unset", "not set", "unknown",
    "(unknown)", "missing", "n/a",
];

static NO_PLACE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"^(?:\d{1,3}(?:\.\d{1,3}){3}(?:[:/ ]|$)|0x[0-9A-Fa-f]{1,16}\b|/[^/\s]+/)"));
static NO_POSITION: LazyLock<Regex> = LazyLock::new(|| regex(r"^\s*[\d.]+\s*(?:ms|us|µs|ns|s|sec|msec)\b"));

/// Whether the value says nothing about anybody. `text` is the line from the value on.
fn may_stay(kind: Kind, name: &[String], value: &str, text: &str) -> bool {
    let value = value.trim();
    if REMOVED.is_match(value) || NO_VALUE.contains(&value.to_lowercase().as_str()) {
        return true;
    }
    let digits = value.bytes().filter(u8::is_ascii_digit).count();
    let count = digits <= 4 && value.bytes().all(|b| b.is_ascii_digit() || matches!(b, b',' | b';' | b')'));
    match kind {
        Kind::Text | Kind::Code => false,
        Kind::TextOrCount | Kind::CodeOrCount => count,
        Kind::Place => NO_PLACE.is_match(value),
        Kind::Position => name.iter().any(|word| word == "lat") && NO_POSITION.is_match(text),
        Kind::User => count || matches!(value, "root" | "user" | "admin"),
        Kind::Weak if name.last().is_some_and(|word| word == "key") => {
            // "rotary: key=19" is a button, and "Host key: SHA256:..." is a checksum that reports need.
            let long = value.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '+' | '/' | '_' | '-'));
            long.map(str::len).max().unwrap_or_default() < 16 || value.contains("SHA256:")
        }
        // "phone: connected" is a state, "phone: Alice" is not.
        Kind::Weak => {
            count || NO_PLACE.is_match(value) || (digits < 5 && !value.starts_with(char::is_uppercase)) || MODEL.is_match(value)
        }
    }
}

/// The model of a phone.
static MODEL: LazyLock<Regex> = LazyLock::new(|| regex(r"^(?:iPhone|iPad|iPod|Android|Apple|USB|Pixel|Galaxy|Samsung|Xiaomi|Redmi|Huawei|OnePlus|[A-Z]{1,3}$)"));

/// The places of all values with a sensitive name in a line, in order.
fn sensitive_values(line: &str) -> Vec<(Kind, Vec<String>, Range<usize>)> {
    let mut found = Vec::new();
    // Up to here everything is decided.
    let mut done = 0;
    let mut at = 0;
    while let Some(separator) = line[at..].find(['=', ':']).map(|n| at + n) {
        let rest = &line[separator..];
        let after = separator + rest.len() - rest.trim_start_matches(['=', ':', '>']).len();
        at = after;
        // `Session::feed`, `https://`
        if rest.starts_with("::") || rest.starts_with("://") {
            continue;
        }
        let Some((kind, name)) = sensitive_name(&line[done..separator]) else { continue };
        let Some(value) = value_in(&line[after..], kind) else { continue };
        let value = after + value.start..after + value.end;
        if !may_stay(kind, &name, &line[value.clone()], &line[value.start..]) {
            (at, done) = (value.end, value.end);
            found.push((kind, name, value));
        }
    }
    found
}

fn without_values(line: &str) -> Cow<'_, str> {
    let values = sensitive_values(line);
    if values.is_empty() {
        return Cow::Borrowed(line);
    }
    let mut out = String::with_capacity(line.len());
    let mut from = 0;
    for (_, _, value) in values {
        out.push_str(&line[from..value.start]);
        out.push_str(GONE);
        from = value.end;
    }
    out.push_str(&line[from..]);
    Cow::Owned(out)
}

// ---------------------------------------------------------------------------------------------------------
// 4. What shows by its shape

struct Rule {
    find: Regex,
    /// It counts only where it does not begin or end in the middle of a word. `_` is no part of a word here,
    /// unlike for `\b`, so that `x_12-34-56-ab-cd-ef_y` is found too.
    whole_words: bool,
    replace: Replace,
}

/// One step for a line: a rule, or a function for what a regular expression cannot say.
enum Step {
    Rule(Rule),
    Own(fn(&str) -> Cow<str>),
}

enum Replace {
    With(&'static str),
    /// Decides for each place; `None` keeps the text.
    If(fn(&Captures) -> Option<String>),
}

fn with(pattern: &str, replacement: &'static str) -> Step {
    Step::Rule(Rule { find: regex(pattern), whole_words: false, replace: Replace::With(replacement) })
}

fn when(pattern: &str, decide: fn(&Captures) -> Option<String>) -> Step {
    Step::Rule(Rule { find: regex(pattern), whole_words: false, replace: Replace::If(decide) })
}

fn words(step: Step) -> Step {
    match step {
        Step::Rule(rule) => Step::Rule(Rule { whole_words: true, ..rule }),
        own => own,
    }
}

/// Whether a word can begin here: also after `\n`, `\r` and `\t` in a text that a program has escaped.
fn begins_word(before: &str) -> bool {
    !before.ends_with(char::is_alphanumeric) || ["\\n", "\\r", "\\t"].iter().any(|escape| before.ends_with(escape))
}

fn ends_word(after: &str) -> bool {
    !after.starts_with(char::is_alphanumeric)
}

impl Rule {
    fn apply<'a>(&self, line: &'a str) -> Cow<'a, str> {
        let mut out = String::new();
        let (mut copied, mut at) = (0, 0);
        while let Some(found) = self.find.captures_at(line, at) {
            let place = found.get(0).expect("the whole match").range();
            let next_char = |from: usize| from + line[from..].chars().next().map_or(1, char::len_utf8);
            let whole = !self.whole_words || (begins_word(&line[..place.start]) && ends_word(&line[place.end..]));
            let new = match &self.replace {
                _ if !whole => None,
                Replace::With(text) => {
                    let mut new = String::new();
                    found.expand(text, &mut new);
                    Some(new)
                }
                Replace::If(decide) => decide(&found),
            };
            match new {
                Some(new) => {
                    out.push_str(&line[copied..place.start]);
                    out.push_str(&new);
                    copied = place.end;
                    at = if place.is_empty() { next_char(place.end) } else { place.end };
                }
                // The next one can begin inside this one.
                None => at = next_char(place.start),
            }
            if at > line.len() {
                break;
            }
        }
        if copied == 0 && out.is_empty() {
            return Cow::Borrowed(line);
        }
        out.push_str(&line[copied..]);
        Cow::Owned(out)
    }
}

fn has_digit(text: &str) -> bool {
    text.bytes().any(|b| b.is_ascii_digit())
}

fn has_letter(text: &str) -> bool {
    text.bytes().any(|b| b.is_ascii_alphabetic())
}

fn is_hex(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The ends of the UUIDs that name a Bluetooth service, by the Bluetooth SIG and by Apple.
const SERVICES: [&str; 2] = ["-0000-1000-8000-00805f9b34fb", "-deca-fade-deca-deafdecacafe"];

/// Things that belong to somebody: "Bob's iPhone".
const OWNED: &str = "iPhone|iPad|iPod|Galaxy|Pixel|phone|Handy|telefon|Samsung|Xiaomi|Redmi|Huawei|OnePlus|MacBook|AirPods|BMW|MINI";
/// Things that no person is the name of: "the car's BMW gateway".
const NO_OWNERS: [&str; 10] = ["car", "unit", "app", "it", "phone", "iphone", "device", "carplay", "auto", "user"];

/// Words next to a name that are no part of it.
const NO_PART_OF_A_NAME: [&str; 44] = [
    "to", "from", "the", "a", "of", "is", "was", "for", "with", "by", "and", "at", "on", "in", "via", "over", "as",
    "phone", "device", "name", "connected", "disconnected", "found", "gone", "ready", "paired", "lost", "now", "not",
    "has", "von", "mit", "und", "ist", "auf", "gefunden", "verbunden", "getrennt", "ile", "ve", "connecting", "new",
    "unplugged", "answers",
];

fn part_of_a_name(word: &str) -> bool {
    !word.is_empty() && !word.contains(['<', '>']) && !NO_PART_OF_A_NAME.contains(&word.to_lowercase().as_str())
}

/// Applied to every line, in this order.
static RULES: LazyLock<Vec<Step>> = LazyLock::new(|| {
    vec![
        // The folder of a user, also of another one than who runs this app. A name can have spaces.
        with(
            r#"(?i)([\\/](?:Users|home|Documents and Settings)[\\/]+)(?:[^\\/"':;,<>|]{1,64}([\\/])|[^\\/\s"':;,)<>]+)"#,
            "${1}<user>${2}",
        ),
        // A hex dump can hold any of the things below, and nobody sees it there. The text column follows it.
        words(with(
            r"(?i)(?:0x)?(?:[0-9a-f]{8}|[0-9a-f]{4}|[0-9a-f]{2})(?:[ \t,:]{1,3}(?:0x)?(?:[0-9a-f]{8}|[0-9a-f]{4}|[0-9a-f]{2})){7,}\b.*$",
            "<hex removed>",
        )),
        // Keys in files and in the form of SSH. A checksum has the name of its file on the same line.
        when(r"(^|\s)([A-Za-z0-9+][A-Za-z0-9+/]{39,}={0,2})\s*$", |c| {
            // Not a long path or name.
            let mixed = [char::is_uppercase, char::is_lowercase, char::is_numeric].iter().all(|kind| c[2].contains(*kind));
            mixed.then(|| format!("{}<key removed>", &c[1]))
        }),
        with(r"\b((?:ssh-|ecdsa-|sk-)[a-z0-9@.-]+\s+)[A-Za-z0-9+/]{16,}=*", "${1}<key removed>"),
        words(with(r"(?i)(key[^\w<]{1,3})[a-z0-9+/]{16,}=*", "${1}<removed>")),
        Step::Own(without_ipv6),
        // Addresses of Bluetooth, Wi-Fi and network devices, also as BlueZ writes them.
        with(r"(?i)[0-9a-f]{1,2}(?::[0-9a-f]{1,2}){5,}", "<address removed>"),
        words(with(r"(?i)[0-9a-f]{2}(?:[- ][0-9a-f]{2}){5}", "<address removed>")),
        words(with(r"(?i)[0-9a-f]{2}(?:_[0-9a-f]{2}){5,}", "<address removed>")),
        words(with(r"(?i)[0-9a-f]{4}\.[0-9a-f]{4}\.[0-9a-f]{4}", "<address removed>")),
        with(r"(?i)(mac|bssid|bdaddr|bt_?addr|hwaddr|ethaddr|device_?id|address|phone)(\W{0,4})[0-9a-f]{12}\b", "${1}${2}<address removed>"),
        // Ids: a UUID is the same in every car only when it names a Bluetooth service.
        words(when(r"(?i)[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}", |c| {
            (!SERVICES.iter().any(|end| c[0].to_ascii_lowercase().ends_with(end))).then(|| "<id removed>".into())
        })),
        words(with(r"(?i)[0-9a-f]{8}-[0-9a-f]{16}", "<id removed>")),
        Step::Own(without_ids),
        // VIN: with a label also its short form. Without one see `without_ids`.
        words(when(r"(?i)(vin|fin|fahrgestell\w*|chassis(?:[ _-]?(?:no|number|nr))?)(\W{1,4})([a-z0-9]{5,17})", |c| {
            has_digit(&c[3]).then(|| format!("{}{}<VIN removed>", &c[1], &c[2]))
        })),
        // The car's own name ends in the last five of its VIN.
        words(when(r"(?i)((?:BMW|MINI)[ _-]?)([a-hj-npr-z0-9]{5})", |c| {
            (c[2].bytes().filter(u8::is_ascii_digit).count() >= 3).then(|| format!("{}xxxxx", &c[1]))
        })),
        // Serial numbers without `=` or `:`.
        words(when(
            r#"(?i)(serial(?:[ _-]?(?:number|no|nr))?|s/n|udid|unique ?device ?id|ecid|imei|imsi|iccid|msisdn|host ?id|device_?id|identity)("?\s*#?\s*"?)([0-9a-z][0-9a-z._:-]{4,})"#,
            |c| has_digit(&c[3]).then(|| format!("{}{}{GONE}", &c[1], &c[2])),
        )),
        with(r"(?i)\b(pair-(?:setup|verify)[^:]{0,12}: iPhone )[^\s,<]+", "${1}<removed>"),
        // Positions, and all of what a GPS receiver says.
        with(r"\$(?:G[A-Z]|P)[A-Z]{3,4},.*$", "<position removed>"),
        words(with(r#"(?i)(lat(?:itude)?|lon(?:gitude)?|lng)("?\s*"?)[+-]?\d[\d.]{3,}"#, "${1}${2}<removed>")),
        with(r"[+-]?\d{1,3}\.\d{4,}\s*[,;/ ]\s*[+-]?\d{1,3}\.\d{4,}", "<position removed>"),
        // Not a temperature.
        with(r#"\d{1,3}(?:\.\d+)?\s*°\s*(?:\d[\d\s.,'"′″°]*[NSEWO]?|[NSEWO]\b)"#, "<position removed>"),
        // Phone numbers and mail addresses.
        with(r"(?i)\b(tel:)[+0-9(%][0-9 ().%+-]{2,}", "${1}<number removed>"),
        with(r"\+[1-9][\d ()/.-]{7,}\d", "<number removed>"),
        words(with(r"\(?\d{3}\)?[-. ]\d{3}[-. ]\d{4}", "<number removed>")),
        with(r"(?i)\b(dial(?:l?ing|led)?\W{1,3})\+?\d[\d ()-]{2,}\d", "${1}<number removed>"),
        // Who calls, and the rest of such a line.
        with(r"(?i)\b((?:incoming|outgoing|missed|active) call|call from)([^\w<]+)[^\s<].*$", "${1}${2}<removed>"),
        words(when(r"(?:00|0|\(0)\d(?:[ ()/.-]{0,2}\d){6,13}", |c| {
            // Not a time, a count or a part of a version.
            let digits = c[0].bytes().filter(u8::is_ascii_digit).count();
            (digits >= 9 && !c[0].contains('.')).then(|| "<number removed>".into())
        })),
        with(r"(?i)[a-z0-9._%+-]+@[a-z0-9-]+(?:\.[a-z0-9-]+)*\.[a-z]{2,}\b", "<mail address removed>"),
        // The telephone and song lists of the instrument cluster.
        with(r"(?i)\b(list [0-9a-f]{1,2}: ).+$", "${1}<removed>"),
        // Secrets in a sentence, and as an option of a command or in XML.
        with(r"(?i)\b((?:password|passphrase|passkey|PIN) is )\S+", "${1}<removed>"),
        with(
            r#"(?i)\b((?:password|passphrase|passkey|psk|PIN)\b (?:from|for|of|in)\b[^:=]{0,60}[:=]\s*)[^\s"'<].*$"#,
            "${1}<removed>",
        ),
        with(r"(?i)\b(PIN\b[^:=]{0,60}[:=]\s*)\d{4,}", "${1}<removed>"),
        when(r#"(^|\s)(--?)([A-Za-z][A-Za-z0-9_-]+)(\s+)([^\s<-][^\n]*?)(\s+--?[A-Za-z]|\s*$)"#, |c| {
            let secret = kind_of(&words_of(&c[3])).is_some_and(|kind| kind == Kind::Text);
            secret.then(|| format!("{}{}{}{}{GONE}{}", &c[1], &c[2], &c[3], &c[4], &c[6]))
        }),
        when(r"<([A-Za-z][\w:.-]*)([^<>]*)>([^<>]+)</", |c| {
            let name = words_of(&c[1]);
            let goes = kind_of(&name).is_some_and(|kind| !may_stay(kind, &name, &c[3], &c[3]));
            goes.then(|| format!("<{}{}>{GONE}</", &c[1], &c[2]))
        }),
        // Names of phones, with the name of a person in them. mDNS names a phone without quotes.
        with(r"(?i)\b(mdns: iPhone's )[^:<]+:", "${1}<name>:"),
        words(when(&format!(r"(?i)((?:[\p{{L}}\d.-]+ ){{0,3}})([\p{{L}}\d.-]+)['’`´]\p{{L}}{{0,4}}\s+({OWNED})"), |c| {
            if NO_OWNERS.contains(&c[2].to_lowercase().as_str()) {
                return None;
            }
            let before: Vec<&str> = c[1].split(' ').filter(|word| !word.is_empty()).collect();
            let kept = before.iter().rposition(|word| !part_of_a_name(word)).map_or(0, |at| at + 1);
            let kept: String = before[..kept].iter().map(|word| format!("{word} ")).collect();
            Some(format!("{kept}{NAME} {}", &c[3]))
        })),
        words(when(
            &format!(r"(?i)({OWNED}) (von|van|de|di|da|of) (?:(?:der|den|la) )?([\p{{L}}\d.'’-]+)((?: [\p{{L}}\d.'’-]+){{0,2}})"),
            |c| {
                let after: Vec<&str> = c[4].split(' ').filter(|word| !word.is_empty()).collect();
                let name = after.iter().position(|word| !part_of_a_name(word)).unwrap_or(after.len());
                let rest: String = after[name..].iter().map(|word| format!(" {word}")).collect();
                Some(format!("{} {} {NAME}{rest}", &c[1], &c[2]))
            },
        )),
        words(with(r"(?i)[\p{L}\d]+(?:-[\p{L}\d]+)*-(iPhone|iPad|Galaxy|Pixel|Handy|MacBook)", "<name>-$1")),
    ]
});

static COLONS: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)[0-9a-f]*:[0-9a-f]*:[0-9a-f:]*(%[a-z0-9_.-]+)?"));

/// An IPv6 address holds the device address or is unique in the world.
fn without_ipv6(line: &str) -> Cow<'_, str> {
    if !line.contains(':') {
        return Cow::Borrowed(line);
    }
    let mut out = String::new();
    let mut copied = 0;
    for found in COLONS.captures_iter(line) {
        let whole = found.get(0).expect("the whole match").range();
        let zone = found.get(1).map_or(whole.end, |zone| zone.start());
        let text = &line[whole.start..zone];
        // No address is longer. A row of numbers and colons like this is a dump.
        let address = if text.len() > 60 {
            Some(whole.clone())
        } else {
            let colons: Vec<usize> = text.match_indices(':').map(|(at, _)| at).collect();
            // "peer:fe80::1" and "from fe80::1: down" have a colon that is not part of the address.
            let starts = std::iter::once(0).chain(colons.iter().map(|at| at + 1));
            let ends: Vec<usize> = std::iter::once(text.len()).chain(colons.iter().rev().copied()).collect();
            starts.flat_map(|start| ends.iter().map(move |end| (start, *end))).find_map(|(start, end)| {
                let ip: std::net::Ipv6Addr = text.get(start..end)?.parse().ok()?;
                let place = whole.start + start..whole.start + end;
                // `Session::feed` is a name in a program.
                let alone = begins_word(&line[..place.start]) && ends_word(&line[place.end..]);
                (alone && !ip.is_loopback() && !ip.is_unspecified())
                    .then(|| if end == text.len() { place.start..whole.end } else { place })
            })
        };
        if let Some(address) = address {
            out.push_str(&line[copied..address.start]);
            out.push_str("<address removed>");
            copied = address.end;
        }
    }
    if copied == 0 {
        return Cow::Borrowed(line);
    }
    out.push_str(&line[copied..]);
    Cow::Owned(out)
}

/// How the VINs of BMW, MINI, Rolls-Royce and the Supra begin.
const VIN_STARTS: [&str; 20] = [
    "WBA", "WBS", "WBY", "WBX", "WB1", "WB3", "WB4", "WB5", "WMW", "WMZ", "WZ1", "4US", "5UX", "5UJ", "5YM", "3MW",
    "3MF", "SCA", "LBV", "X4X",
];

static CHECKSUM: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)sha-?(?:1|256|512)|md5|checksum|cksum|digest"));

/// VINs, device addresses and long ids that stand by themselves or right next to other letters, as in
/// "DIAGADR10BMWMAC001122334455BMWVINWBA...".
fn without_ids(line: &str) -> Cow<'_, str> {
    let mut out = String::new();
    let mut copied = 0;
    let mut start = 0;
    while let Some(first) = line[start..].find(|c: char| c.is_ascii_alphanumeric()).map(|n| start + n) {
        let end = line[first..].find(|c: char| !c.is_ascii_alphanumeric()).map_or(line.len(), |n| first + n);
        start = end;
        // `\nWBA...` in a text that a program has escaped.
        let escaped = line[..first].ends_with('\\') && line[first..end].starts_with(['n', 'r', 't']);
        let first = first + escaped as usize;
        for (place, instead) in ids_in(&line[..first], &line[first..end], &line[end..]) {
            out.push_str(&line[copied..first + place.start]);
            out.push_str(instead);
            copied = first + place.end;
        }
    }
    if copied == 0 {
        return Cow::Borrowed(line);
    }
    out.push_str(&line[copied..]);
    Cow::Owned(out)
}

/// The places in `run`, letters and digits without a gap. `before` and `after`: the rest of the line.
fn ids_in(before: &str, run: &str, after: &str) -> Vec<(Range<usize>, &'static str)> {
    // Shorter ones are names, numbers and versions.
    if run.len() < 10 {
        return Vec::new();
    }
    let digits = run.strip_prefix("0x").or(run.strip_prefix("0X")).unwrap_or(run);
    if is_hex(digits) && digits.len() >= 20 {
        // A checksum of a file is no secret, and reports need it. `md5sum` writes "0123...  name".
        let listed = before.trim().is_empty() && (after.starts_with("  ") || after.starts_with(" *"));
        let checksum = [32, 40, 64, 128].contains(&digits.len()) && (listed || CHECKSUM.is_match(before));
        return if checksum { Vec::new() } else { vec![(0..run.len(), "<id removed>")] };
    }
    // Twelve digits without a letter are usually a time or a version, and `0x7f0012345678` is a place in memory.
    if is_hex(run) && run.len() == 12 && has_letter(run) {
        let service = SERVICES.iter().any(|end| end.ends_with(&run.to_ascii_lowercase()));
        return if service { Vec::new() } else { vec![(0..run.len(), "<address removed>")] };
    }
    let upper = run.to_ascii_uppercase();
    let is_vin = |text: &str| text.bytes().all(|b| b.is_ascii_alphanumeric() && !matches!(b, b'I' | b'O' | b'Q'));
    if run.len() == 17 && is_vin(&upper) && has_digit(run) && has_letter(run) {
        // Written small it can be something else.
        if upper == run || VIN_STARTS.iter().any(|start| upper.starts_with(start)) {
            return vec![(0..17, "<VIN removed>")];
        }
    }
    let mut found = Vec::new();
    let mut at = 0;
    while at < run.len() {
        let rest = &upper[at..];
        let long_vin = || {
            let vin = rest.get(..17).filter(|vin| is_vin(vin) && vin[13..].bytes().all(|b| b.is_ascii_digit()))?;
            VIN_STARTS.iter().any(|start| vin.starts_with(start)).then_some((0, 17, "<VIN removed>"))
        };
        // "VINV123456" has the short form.
        let short_vin = || {
            let vin = rest.strip_prefix("VIN").filter(|vin| vin.len() == 7 || vin.len() == 17)?;
            has_digit(vin).then_some((3, rest.len(), "<VIN removed>"))
        };
        let address = || {
            let address = rest.strip_prefix("MAC")?.get(..12)?;
            is_hex(address).then_some((3, 15, "<address removed>"))
        };
        match long_vin().or_else(short_vin).or_else(address) {
            Some((from, to, instead)) => {
                found.push((at + from..at + to, instead));
                at += to;
            }
            None => at += 1,
        }
    }
    found
}

// ---------------------------------------------------------------------------------------------------------
// 5. Texts in quotes

/// On a line with one of these words a text in quotes can be a name, a road, a song or a password.
static PERSONAL: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)ssid|pass|psk|\bpin\b|secret|token|name|phone|ipad|bluetooth|\bbt|device|contact|call|dial|favou?rit|road|street|\bnav|next|arrow|route|destin|address|city|town|\bpoi\b|maneuver|location|song|artist|title|album|station|track|access point|wi-?fi|mdns|wireless|text|message|sms|mail|user|owner|announced",
    )
});

/// Names of phones and networks that stand in quotes, or in the line of carplayd that names a phone.
static NAMED: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    vec![
        regex(r#"device connected name="(.+)" model=""#),
        regex(
            r#"(?i)\b(?:iphone|ipad|phone|device|name|ssid|access point|wi-?fi|named|announced)["']?\s{0,2}[=:]?\s{0,2}["']([^"'<>\n]{3,64})["']"#,
        ),
    ]
});

/// The name of a person in the name of a phone.
static OWNER: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    vec![
        regex(&format!(r"^([\p{{L}}\d .-]{{3,40}}?)['’`´]\p{{L}}{{0,4}}\s+(?i:{OWNED})")),
        regex(&format!(r"^(?i:{OWNED}) (?i:von|van|de|di|da|of) ([\p{{L}}\d .-]{{3,40}})$")),
    ]
});

/// Words that are no personal name, though a phone, a network or a program can have them as its name.
const NO_NAMES: [&str; 60] = [
    "iphone", "ipad", "ipod", "phone", "mobile", "device", "android", "android auto", "carplay", "apple carplay",
    "apple", "samsung", "galaxy", "pixel", "bluetooth", "wifi", "wi-fi", "wlan", "hotspot", "access point", "network",
    "wireless", "cable", "usb", "ncm", "iap", "iap2", "hfp", "a2dp", "avrcp", "aap", "ssh", "tcp", "udp", "dhcp", "dns",
    "ssid", "name", "unknown", "none", "null", "true", "false", "default", "service", "error", "ready", "running",
    "started", "stopped", "connected", "bmw", "mini", "nbt", "evo", "cic", "root", "user", "admin", "test",
];

/// A name that this app or the texts told.
struct Known {
    value: String,
    instead: &'static str,
    /// Finds it in capital and small letters. `None`: exactly as it is.
    find: Option<Regex>,
}

/// Removes personal data from texts that belong together.
pub struct Redactor {
    /// Longest first.
    known: Vec<Known>,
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
            known.add(&home.replace('\\', "\\\\"), "~", true);
            known.add(&home.replace('\\', "/"), "~", true);
            known.add(&home, "~", true);
            known.add_name(&user, "<user>");
        }
        known
    }

    fn add(&mut self, value: &str, instead: &'static str, any_case: bool) {
        // One letter or a "/" would tear every text apart.
        if value.trim().chars().count() < 2 || self.known.iter().any(|k| k.value == value) {
            return;
        }
        let find = any_case.then(|| Regex::new(&format!("(?i){}", regex::escape(value))).ok()).flatten();
        self.known.push(Known { value: value.to_string(), instead, find });
        self.known.sort_by_key(|k| std::cmp::Reverse(k.value.len()));
    }

    fn add_name(&mut self, name: &str, instead: &'static str) {
        let name = name.trim();
        if name.chars().count() >= 3 && !NO_NAMES.contains(&name.to_lowercase().as_str()) {
            self.add(name, instead, true);
        }
    }

    /// The password of the head unit, which the app knows.
    pub fn add_secret(&mut self, secret: &str) {
        self.add(secret, GONE, false);
    }

    /// Collects the names of phones, people and networks, so that they also go where no rule sees them.
    pub fn learn(&mut self, text: &str) {
        let text = without_terminal_commands(text);
        let mut names: Vec<String> = Vec::new();
        for pattern in NAMED.iter() {
            names.extend(pattern.captures_iter(&text).map(|found| found[1].to_string()));
        }
        for line in text.lines().filter(|line| line.len() <= MAX_LINE_BYTES) {
            for (kind, words, value) in sensitive_values(line) {
                // The name of a computer is also a folder or a program.
                let names_somebody = words.iter().any(|word| {
                    ["ssid", "essid", "name", "caller", "contact", "owner"].iter().any(|name| word.ends_with(name))
                });
                if kind == Kind::Text && names_somebody && !words.iter().any(|word| word == "host") {
                    names.push(line[value].trim_matches(['"', '\'', ',', ';', ' ']).to_string());
                }
            }
        }
        for name in names {
            // A path, a number or a setting of a package.
            if name.contains(['/', '=', '<', '>']) || !name.chars().any(char::is_alphabetic) || name.len() > 64 {
                continue;
            }
            for owner in OWNER.iter().filter_map(|pattern| Some(pattern.captures(&name)?[1].to_string())) {
                self.add_name(&owner, NAME);
            }
            self.add_name(&name, NAME);
        }
    }

    /// The text without personal data, and without anything that a terminal would obey.
    pub fn clean(&self, text: &str) -> String {
        let mut text = without_terminal_commands(text);
        for known in &self.known {
            if let Cow::Owned(new) = known.remove_from(&text) {
                text = new;
            }
        }
        let mut out = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            let body = line.trim_end_matches(['\n', '\r']);
            out.push_str(&clean_line(body));
            out.push_str(&line[body.len()..]);
        }
        printable(&out)
    }
}

fn clean_line(line: &str) -> String {
    if line.len() > MAX_LINE_BYTES {
        return "<long line removed>".into();
    }
    let mut line = without_values(line).into_owned();
    for step in RULES.iter() {
        let new = match step {
            Step::Rule(rule) => rule.apply(&line),
            Step::Own(function) => function(&line),
        };
        if let Cow::Owned(new) = new {
            line = new;
        }
    }
    if PERSONAL.is_match(&line) {
        line = without_quoted(&line, '"');
        line = without_quoted(&line, '\'');
    }
    line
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

impl Known {
    /// Replaces the value where it is not a part of a longer word: a user called "bmw" must not cut "bmwx".
    fn remove_from<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let next = |from: usize| match &self.find {
            Some(find) => find.find_at(text, from).map(|found| found.range()),
            None => text[from..].find(&self.value).map(|at| from + at..from + at + self.value.len()),
        };
        let mut out = String::new();
        let (mut copied, mut at) = (0, 0);
        while let Some(place) = next(at) {
            let found = &text[place.clone()];
            // A long value is no accident: a password goes even if something is written directly next to it.
            let part_of_a_word = self.value.chars().count() < 8
                && ((found.starts_with(char::is_alphanumeric) && !begins_word(&text[..place.start]))
                    || (found.ends_with(char::is_alphanumeric) && !ends_word(&text[place.end..])));
            at = place.end;
            if !part_of_a_word {
                out.push_str(&text[copied..place.start]);
                out.push_str(self.instead);
                copied = place.end;
            }
        }
        if copied == 0 {
            return Cow::Borrowed(text);
        }
        out.push_str(&text[copied..]);
        Cow::Owned(out)
    }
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
            // One word after a slash can be a password.
            || (inside.starts_with('/') && inside[1..].contains('/') && !inside.contains(' '))
            || (inside.len() <= 3 && inside.bytes().all(|b| b.is_ascii_digit()))
            || REMOVED.is_match(inside)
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

    /// `(text, what must be gone)`, one row for every form in which a review found a leak.
    const LEAKS: &[(&str, &[&str])] = &[
        // Colours in and around words, as they come and as the session log shows them
        ("\x1b[32mWBA1C31000V123456\x1b[0m", &["V123456"]),
        ("\\u{1b}[32mWBA1C31000V123456\\u{1b}[0m", &["V123456"]),
        ("VIN \\u{9b}1mV123456\\u{9b}0m", &["V123456"]),
        ("\x1b[1;34m12:34:56:ab:cd:ef\x1b[m", &["ab:cd"]),
        ("s\x1b[1msid=Ho\x1b[0mmeWiFi", &["Ho", "WiFi"]),
        ("pass\\u{1b}[0mphrase\\u{1b}[33m=\\u{1b}[1mhunter22\\u{1b}[0m", &["hunter22"]),
        ("\\x1b[31mpassword\\033[0m: hunter22", &["hunter22"]),
        ("\x1b]0;Bobs phone\x07ssid=\x1b]8;;x\x1b\\Home\x1b]8;;\x1b\\", &["Bobs", "Home"]),
        ("\\u{1b}]0;Bobs phone\\u{7} up", &["Bobs"]),
        ("done\\u{d}WBA1C31000V123456\\u{d}", &["V123456"]),
        (r"answer: \nWBA1C31000V123456\r\nssid=Home\n12:34:56:ab:cd:ef", &["V123456", "Home", "ab:cd"]),
        // Next to each other, without quotes
        ("ssid=HomeWiFi passphrase=SuperSecret123 security=3", &["HomeWiFi", "SuperSecret123"]),
        ("ssid=a psk=b token=c secret=d pin=1234", &["=a", "=b", "=c", "=d", "1234"]),
        ("ssid[0]=Home net psk[0]=hunter 22", &["Home", "net", "hunter", "22"]),
        ("ssid: HomeWiFi, passphrase: hunter22", &["HomeWiFi", "hunter22"]),
        // In quotes, in JSON and in a configuration
        (r#"secret="hunter22""#, &["hunter22"]),
        (r#"{"token": "hunter22"}"#, &["hunter22"]),
        (r#"{"token":"hunter22","n":1}"#, &["hunter22"]),
        (r#"{\"token\": \"hunter22\", \"n\": 1}"#, &["hunter22"]),
        (r#"token = "a\"hunter22\"b" n=1"#, &["hunter22"]),
        (r#"token="hunter22"#, &["hunter22"]),
        (r#"token="a"hunter22"#, &["hunter22"]),
        ("api_key='hunter22'", &["hunter22"]),
        ("apiKey: hunter22", &["hunter22"]),
        ("API-KEY: hunter22", &["hunter22"]),
        ("wifi.auth_key_2=hunter22", &["hunter22"]),
        (r#"link_key="00 11 22 33""#, &["11", "33"]),
        ("linkKey=00 11 22 33", &["11", "33"]),
        ("Link Key: 00 11 22 33", &["11", "33"]),
        ("pin_code=1234", &["1234"]),
        (r#""setup_code": "123-45-678""#, &["123", "678"]),
        ("setupCode=123-45-678", &["123", "678"]),
        (r#"{"city": "Munich"}"#, &["Munich"]),
        (r#"{"town":"Bonn","poi":"Zoo","dest":"Work"}"#, &["Bonn", "Zoo", "Work"]),
        ("town=Bonn", &["Bonn"]),
        ("next_road_name='/Lindenweg'", &["Linden"]),
        (r#"maneuver_description="Turn left into Lindenweg""#, &["left", "Linden"]),
        ("maneuverDescription: Turn left into Lindenweg", &["left", "Linden"]),
        (r#"passphrase="/hunter22""#, &["hunter22"]),
        ("the passphrase '/hunter22' was read", &["hunter22"]),
        (r#""ssids": ["Home", "Work"], "n": 2"#, &["Home", "Work"]),
        (r#""contact": {"first": "Bob", "n": 2}, "x": 1"#, &["Bob"]),
        ("<password>hunter22</password>", &["hunter22"]),
        ("wpa_cli --passphrase hunter22 --verbose", &["hunter22"]),
        // Signs that a value can have
        ("wpa_passphrase=my,secret123", &["my", "secret123"]),
        ("wpa_passphrase=my;sec)ret}123 security=3", &["my", "sec)", "123"]),
        ("ssid=Home, 5GHz.", &["Home", "5GHz"]),
        ("ssid=Home (5GHz) net", &["Home", "5GHz", "net"]),
        ("WIFI_PASSWORD=hunter22", &["hunter22"]),
        ("wifiPassword=hunter22", &["hunter22"]),
        ("mypassword=hunter22", &["hunter22"]),
        // Device addresses
        ("peer:fe80::1034:56ff:feab:cdef%en0", &["fe80", "cdef", "en0"]),
        ("device:2003:1:2:3:1034:56ff:feab:cdef", &["2003", "cdef"]),
        ("from fe80::1034:56ff:feab:cdef: down", &["cdef"]),
        ("mac_addr=123456789012", &["123456789012"]),
        ("mac_addr=123456789012, bt_mac=223456789012", &["123456789012", "223456789012"]),
        ("bt_mac=AB:CD:EF:12:34:56", &["AB:CD"]),
        ("btMac: abcdef123456", &["abcdef"]),
        ("log_12:34:56:ab:cd:ef_1", &["ab:cd"]),
        ("log_12-34-56-ab-cd-ef_1", &["ab-cd"]),
        ("tick bt_123456abcdef.on", &["123456abcdef"]),
        ("DIAGADR10BMWMAC001122334455BMWVINWBA1C31000V123456", &["001122334455", "V123456"]),
        // Positions
        ("gps_lat=51.500729 gps_lon=-0.12", &["51.5", "0.12"]),
        ("lat=+51.5", &["51.5"]),
        ("lat=51 lon=7", &["51", "=7"]),
        ("latitude_e7=515007290 longitudeE7=-1246250", &["515007290", "1246250"]),
        ("GPS: 51.5 / 7.1", &["51.5", "7.1"]),
        ("at +51.500729,+7.124625", &["500729", "124625"]),
        // VINs
        ("short_vin=V123456", &["V123456"]),
        ("vin7=V123456", &["V123456"]),
        ("vin7: \"V123456\"", &["V123456"]),
        ("shortVin=V123456 step=3", &["V123456"]),
        ("BMWVINWBA1C31000V123456", &["V123456"]),
        ("wz1db0000lw123456", &["123456"]),
        ("WZ1DB0000LW123456", &["123456"]),
        ("file_WBA1C31000V123456_1.log", &["V123456"]),
        ("VINV123456", &["V123456"]),
        // Keys
        ("public_key=YWJjZGVmZ2hpamtsbW5vcA==", &["YWJj", "vcA"]),
        ("private-key: abc def", &["abc", "def"]),
        ("ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAAB bob", &["AAAAB3Nza"]),
        ("id 0x0123456789abcdef0123", &["456789"]),
        ("0x00112233445566778899aabbccddeeff", &["445566"]),
        ("MIIEpAIBAAKCAQEA7bq1c2xvbmdiYXNlNjRsaW5lb2ZhcHJpdmF0ZWtleQ", &["MIIEp"]),
        // Phone numbers
        ("phone_number=05321234567", &["0532", "4567"]),
        ("phoneNumber: 0532 123 45 67", &["0532", "123", "67"]),
        ("caller_id=0170-1234567", &["0170", "1234567"]),
        ("caller_number=555-123-4567", &["555", "4567"]),
        ("ring 555-123-4567", &["4567"]),
        ("ring (555) 123-4567", &["4567"]),
        ("ring 0700 900 123 now", &["900"]),
        ("phone=05321234567 state=2", &["0532"]),
        ("number: 05321234567", &["0532"]),
        ("[Cluster] incoming call: Alice 0700 900 123", &["Alice", "0700", "123"]),
        ("[Cluster] incoming call from Alice 0700 900 123", &["Alice", "0700", "123"]),
        ("missed call Alice", &["Alice"]),
        ("caller=Alice Miller", &["Alice", "Miller"]),
        ("contact_name=Alice Miller id=3", &["Alice", "Miller"]),
        // Names
        ("connected to Bob Smith's iPhone now", &["Bob", "Smith"]),
        ("connected to bob smith's iphone now", &["bob", "smith"]),
        ("found James' iPhone", &["James"]),
        ("found Bob’s iPhone", &["Bob"]),
        ("Ali'nin iPhone'u", &["Ali"]),
        ("iPhone von Max Mustermann", &["Max", "Muster"]),
        ("iPhone von Max Mustermann gefunden", &["Max", "Muster"]),
        ("iphone von max mustermann verbunden", &["max", "muster"]),
        ("iPhone de Juan Pérez", &["Juan", "Pérez"]),
        ("host Bob-Smiths-iPhone.local", &["Bob", "Smith"]),
        ("device_name=Bob", &["Bob"]),
        ("owner: Bob", &["Bob"]),
        ("user=bob", &["bob"]),
        (r"C:\Users\Bob Miller\x.log", &["Bob", "Miller"]),
    ];

    #[test]
    fn a_sensitive_name_removes_its_value_in_every_form() {
        let mut leaks = Vec::new();
        for (line, private) in LEAKS {
            let cleaned = clean(line);
            // Also as a line of the session log, which `Logger` writes in a safe form.
            let exported = clean(&format!("[2026-12-29T12:34:56Z] [INFO] [nbt] {}\n", printable(line)));
            for private in *private {
                if cleaned.contains(private) || exported.contains(private) {
                    leaks.push(format!("{private:?} of {line:?} is in {cleaned:?} or {exported:?}"));
                }
            }
            assert!(exported.starts_with("[2026-12-29T12:34:56Z] [INFO] [nbt] "), "{exported}");
            assert_eq!(clean(&cleaned), cleaned, "cleaned again");
        }
        assert!(leaks.is_empty(), "{leaks:#?}");
    }

    /// Every sensitive name with every way to write a name and a value.
    #[test]
    fn every_sensitive_name_counts_in_every_way_to_write_it() {
        let mut leaks = Vec::new();
        for (kind, names) in TERMS {
            // Large enough for no count, with a capital letter, and no IP address or time.
            let secret = if *kind == Kind::Position { "51.98765" } else { "Zq98765" };
            for name in names.split(' ') {
                let capital: String = name.chars().next().unwrap().to_uppercase().chain(name.chars().skip(1)).collect();
                for name in [
                    name.to_string(), name.to_uppercase(), format!("x_{name}"), format!("x-{name}-2"), format!("{name}.x"),
                    format!("my{capital}"), format!("the {name}"),
                ] {
                    for line in [
                        format!("{name}={secret}"), format!("{name}: {secret}"), format!("{name} = {secret}, a=1"),
                        format!("a=1 {name}={secret} b=2"), format!("{{\"{name}\": \"{secret}\"}}"), format!("'{name}':'{secret}'"),
                        format!("{{\\\"{name}\\\":\\\"{secret}\\\"}}"), format!("{name}=\"x {secret} \\\"y\" b=2"),
                    ] {
                        let cleaned = clean(&line);
                        if cleaned.contains("98765") {
                            leaks.push(format!("{line} -> {cleaned}"));
                        }
                        let others = ["a=1", " b=2"].iter().all(|other| !line.starts_with(other) || cleaned.contains(other));
                        assert!(others && clean(&cleaned) == cleaned, "{line} -> {cleaned}");
                    }
                }
            }
        }
        assert!(leaks.is_empty(), "{} of them: {:#?}", leaks.len(), &leaks[..leaks.len().min(30)]);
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
            // States and steps of the packages
            "12.345 step: CarPlay: starting",
            "15.000 step: ready",
            "AA_STEP 1.000 Android Auto: version exchange",
            "state=usb_not_enabled phone=0 session=12 reboot=0 kind=none",
            "running=a selected=b slot=a",
            "version 2026.12.29.199-6cc5944b (slot-a)",
            "usb: the iPhone was unplugged",
            "usb: no CarPlay configuration (multiplexor + NCM) after the request",
            "lockdown: no answer",
            "[AASession] Protocol refused: 1.6 status=1",
            "AASession::feed(0x1f, 12) at 0x7f0012345678",
            "native_service terminated SIGSEGV code=1 fltno=11 ip=08048b2c mapaddr=0004ab2c",
            "Free space on the head unit: 1024 MB.",
            "Ticked phones: 1 for the cable, 2 for wireless.",
            "ssid=none security=3 channel=36",
            "password: (empty)",
            "/dev/hd0t177 2048000 1024000 1024000 50% /var/opt/hmi/",
            "-rwxr-xr-x  1 root      root       5261550 Dec 29 12:34 native_service",
            "    4711 ./native_service /fs/ram3/nbt-aa-native",
            "1 io-usb: Error on Control Transfer, status 0x0d, pid 4711, len 64",
            // What this app writes
            "Connecting via SSH to root@169.254.199.99:22...",
            "Connected. Host key: SHA256:ccBSjAKu0zGcw8z2GuJpODkfbHkHFg+6hJRdU9HjB2Q",
            "SHA-256 mismatch for https://github.com/x/y/z.zip: expected 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef, got 1123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "SHA-256 mismatch for 'native_service' inside archive (expected 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef)",
            "Checksum mismatch after uploading /x/y: expected 930766865 9, got 4294967295 0 /x/y",
            "Uploading slot/native_service (5261550 bytes)...",
            "169.254.199.99 (Default ENET): port 22 SSH answers, port 31 closed",
            "0123456789abcdef0123456789abcdef  opt/aa/run.sh",
            "etc/udev/rules.d/99-ipod_entrycarplay-usbcfg.rules",
            "the car's BMW gateway answers, temperature 45°C",
            "SSH password authentication error: Channel send error",
            "error calling ioctl(3), the call to open failed",
            "SSH authentication failed. Check root password (or leave empty on unlocked NBT EVO).",
            "Software 007.001.051 is in the 007.xxx family",
            "iDrive Installer 0.1.0-beta.4 on macos",
            "Saved: 2026-12-29 12:34 UTC",
            "/fs/ram3/nbt-aa-native/capture-1.log: is not a text file",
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

        // Three letters, small and capital ones, a person in the name of a phone, and names without quotes.
        let mut redactor = Redactor::for_user(Some("/Users/Zoe".into()));
        redactor.learn(
            "phone 'Bob' joined\n\x1b[1mname=\x1b[0m\"Max Mustermann's iPhone\"\nssid=Teichnetz ch=6\nname=\"USB\"\nhost_name=entrynav",
        );
        assert_eq!(
            redactor.clean("BOB bob_1 bobsled; MAX MUSTERMANN; teichnetz is up; usb entrynav; zoe ZOE zoey"),
            "<name> <name>_1 bobsled; <name>; <name> is up; usb entrynav; <user> <user> zoey"
        );
    }

    #[test]
    fn nothing_that_a_terminal_obeys_stays() {
        let mut redactor = Redactor::for_user(None);
        redactor.add_secret("hunter22");
        assert_eq!(redactor.clean("a\x1b[2Jb\rc\u{9b}31m\0\td hun\x1b[0mter22\r\n"), "ab\\u{d}c\\u{0}\td <removed>\r\n");
        // The session log has it as text. It stays what it is.
        assert_eq!(redactor.clean("a\\u{1b}[2Jb\\u{d}c\\u{7}"), "ab\\u{d}c\\u{7}");
        assert_eq!(redactor.clean("a\x1b[31"), "a");
        assert_eq!(redactor.clean("a\x1b"), "a");
        assert_eq!(redactor.clean("\\u{41}\\u{a}"), "\\u{41}\\u{a}");
        assert_eq!(redactor.clean(&"x".repeat(MAX_LINE_BYTES + 1)), "<long line removed>");
    }

    /// Texts of a head unit can be anything. No rule may take long or stop the app.
    #[test]
    fn odd_lines_take_no_long_time() {
        let start = std::time::Instant::now();
        for part in ["a", "0", ":", "=", "a:", "0:", "a=", "ab ", "\"", "'\"", "\\", "\\\"", "ssid=", "ssid=\"", "x='", "12 ", "-", "é'", "1.", "[", "{x:", "\x1b[", "Bob's "] {
            let line = part.repeat(8 * 1024 / part.len());
            let cleaned = clean(&line);
            assert_eq!(clean(&cleaned), cleaned, "{part}");
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(60), "{:?}", start.elapsed());
    }
}
