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
//! 3. A value goes when the name in front of it is a sensitive one (`TERMS`), also that of an option of a
//!    command. Behind a name that is often harmless (`Kind::Weak`) a value stays if it says nothing about
//!    anybody, like a state, a number or a version (`says_nothing`).
//! 4. What shows by its shape goes without a name in front of it (`RULES`, `without_ids`).
//! 5. Texts in quotes go on lines that are about people, phones, networks or roads, unless they are ordinary
//!    words.
//!
//! The kinds of data follow the rules of valinet/nbt-aacp and kdrcoding/bmw-headunit-carplay. Some rules
//! and the idea to learn the names of phones first are from `desktop/internal/unit/redact.go` of
//! oguzkarcan/EntryNav2-CarPlay (© Oğuz Karcan, GPL-3.0), see NOTICE.md.

use regex::{Captures, Regex};
use std::borrow::Cow;
use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::LazyLock;

/// In place of what was removed.
const GONE: &str = "<removed>";
const NAME: &str = "<name>";
/// No line of a log is longer. Every step below takes a time that grows with the length of a line and no faster,
/// also for a line that somebody made for that.
const MAX_LINE_BYTES: usize = 64 * 1024;
/// So much of a value is enough to see what it is.
const ENOUGH_BYTES: usize = 128;

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a rule of this file")
}

// ---------------------------------------------------------------------------------------------------------
// 1. Terminal commands

/// Control characters as `printable` of the logger writes them.
static ESCAPED: LazyLock<Regex> = LazyLock::new(|| regex(r"\\u\{([0-9a-f]{1,2})\}"));
/// The escape character as programs write it, in front of a colour.
static ESCAPE_AS_TEXT: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)(?:\\(?:x1b|0?33|e|u001b)|\^\[)\["));
/// The same in front of a title or another text for the terminal, up to its end or the end of the line. `\a` is no
/// end, because a title can be the path of a folder.
static TITLE_AS_TEXT: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?ix)
        (?: (?: \\(?:x1b|0?33|e|u001b) | \^\[ ) \] | (?: \\(?:x1b|033|u001b) ) [PX^_] )
        [^\n]*?
        (?: \\x07 | \\0{0,2}7 | \\u0007 | \^G | \\x9c | \x07 | \x{9c} | (?: \\(?:x1b|0?33|e|u001b) | \^\[ | \x1b ) \\{1,2} | \n | \z )",
    )
});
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
    // The end of the line stays.
    let text = TITLE_AS_TEXT.replace_all(&text, |c: &Captures| if c[0].ends_with('\n') { "\n" } else { "" });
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
    /// Any text. After `name=` up to the next ` name=`, otherwise up to the end of the line.
    Text,
    /// Any text, always up to the end of the line: it has names and values itself.
    Line,
    /// The name of a place. An IP address or a path is none.
    Place,
    /// Something without spaces, or groups of letters and digits.
    Code,
    /// The same, but a short number is only a count, an index or the type of a device.
    CodeOrCount,
    /// A position on the earth. A time ("lat=3.2 ms") is none.
    Position,
    /// The name of an account. That of the head unit is the same everywhere.
    User,
    /// The key of an SSH server. Reports need its checksum.
    HostKey,
    /// Only "key": a button, a setting or a secret.
    Key,
    /// The word says little, so the value stays if `says_nothing` knows all of it.
    Weak,
}

/// Sensitive names, in small letters and without what joins their words: `link_key`, `linkKey`, `LINK-KEY`
/// and "Link key" are all "linkkey". Other words can stand before and after them: `bt.link_key_2`.
const TERMS: &[(Kind, &str)] = &[
    // Secrets
    (Kind::Text, "password pass passwd pwd passphrase passwort kennwort passkey passcode psk pskkey presharedkey"),
    (Kind::Text, "secret token credential credentials jwt"),
    (Kind::Line, "cookie bearer authorization"),
    (Kind::Text, "authkey linkkey apikey privatekey publickey sharedkey secretkey accesskey sessionkey pairingkey pairkey"),
    (Kind::Text, "encryptionkey masterkey networkkey wepkey wifikey wpakey securitykey aeskey ltk irk csrk"),
    (Kind::HostKey, "hostkey sshkey sshhostkey"),
    (Kind::Text, "pin pincode wpspin setupcode paircode pairingcode accesscode verificationcode confirmationcode"),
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
    (Kind::Weak, "call callfrom callto calling dial dialed dialled dialing dialling favourite favorite favourites favorites contacts"),
    (Kind::Weak, "phone telefon number address addr adresse"),
    // Places
    (Kind::Position, "lat latitude lon lng longitude"),
    (Kind::Weak, "gps gnss coordinate coordinates coords geo waypoint"),
    (Kind::Place, "road roadname street streetname strasse straße destination destinationname dest city cityname town"),
    (Kind::Place, "village poi poiname location postcode postalcode plz homeaddress workaddress junction"),
    (Kind::Place, "maneuverdescription manoeuvredescription maneuvertext"),
    // Music and menus
    (Kind::Weak, "title menutitle song songtitle artist album trackname"),
];

/// These also count in the middle of a word: `wifipassword`, `homessid`.
const ALWAYS: [&str; 7] = ["password", "passwd", "passphrase", "passwort", "kennwort", "passkey", "ssid"];

static KINDS: LazyLock<HashMap<&'static str, Kind>> = LazyLock::new(|| {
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
            Kind::Text | Kind::Line => 0,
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
    // `bt_key` is taken for a secret.
    (words.last().is_some_and(|word| word == "key")).then_some(if words.len() == 1 { Kind::Key } else { Kind::Text })
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.')
}

/// The last `most` bytes of a text, or a few less.
fn end_of(text: &str, most: usize) -> &str {
    let mut from = text.len().saturating_sub(most);
    while !text.is_char_boundary(from) {
        from += 1;
    }
    &text[from..]
}

/// The first `most` bytes of a text, or a few less.
fn start_of(text: &str, most: usize) -> &str {
    let mut to = most.min(text.len());
    while !text.is_char_boundary(to) {
        to -= 1;
    }
    &text[..to]
}

/// What stands in front of `=` or `:`, if it is a sensitive name. It can have quotes, an index and a remark in
/// brackets. In a sentence the last words count: "Link key: 00".
fn sensitive_name(before: &str) -> Option<(Kind, Vec<String>)> {
    let mut rest = end_of(before, 320).trim_end();
    for (open, close, most) in [('(', ')', 24), ('[', ']', 12)] {
        if let Some(inside) = rest.strip_suffix(close) {
            if let Some(at) = end_of(inside, most).rfind(open) {
                rest = rest[..inside.len() - end_of(inside, most).len() + at].trim_end();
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
    LazyLock::new(|| regex(r#"\s+(?:--?)?["']?[A-Za-z_][A-Za-z0-9_.\-]{0,60}(?:\[\w{0,12}\])?["']?=[^=\s]"#));

/// What follows a quote that really ends a value.
static AFTER_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    regex(r#"^(?:\s*[,;.]?\s*$|\s*[)}\]>]|\s*[,;&|]?\s*(?:\\*["'])?(?:<[a-z]+>|[A-Za-z_][A-Za-z0-9_.\- ]{0,60})(?:\\*["'])?\s*[=:])"#)
});

/// A number or a word of JSON as the value of a name in quotes.
static JSON_VALUE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"^(?:-?\d[\d.eE+-]{0,30}|true|false|null)\s*(?:[,}\]]|$)"));

/// Where the texts in quotes can end that begin with the same quote behind the same number of backslashes.
#[derive(Default)]
struct Ends {
    /// Where the rest of the line shows that it is the end.
    clear: Vec<usize>,
    last: Option<usize>,
}

/// A line, and what a value in it needs to know about the rest of the line. It is looked up only once for all
/// values: a line can have thousands of names.
struct Line<'a> {
    text: &'a str,
    /// Where `NEXT_NAME` begins.
    names: OnceCell<Vec<usize>>,
    /// The quotes with the number of backslashes before them, and whether a value clearly ends there.
    quotes: OnceCell<Vec<(usize, char, usize, bool)>>,
    ends: RefCell<HashMap<(char, usize), Rc<Ends>>>,
    /// The ends of the groups in `[]` and `{}`, by their starts.
    groups: OnceCell<HashMap<usize, usize>>,
}

impl<'a> Line<'a> {
    fn new(text: &'a str) -> Self {
        Self { text, names: OnceCell::new(), quotes: OnceCell::new(), ends: RefCell::default(), groups: OnceCell::new() }
    }

    /// Where the next ` name=` begins, or the end of the line.
    fn next_name(&self, from: usize) -> usize {
        let names = self.names.get_or_init(|| NEXT_NAME.find_iter(self.text).map(|name| name.start()).collect());
        names.get(names.partition_point(|name| *name < from)).copied().unwrap_or(self.text.trim_end().len()).max(from)
    }

    /// The end of a text in quotes. `slashes`: how many backslashes stand before its first quote.
    fn end_of_quoted(&self, start: usize, quote: char, slashes: usize) -> Option<usize> {
        let quotes = self.quotes.get_or_init(|| {
            let mut quotes = Vec::new();
            let mut slashes = 0;
            for (at, c) in self.text.char_indices() {
                if QUOTES.contains(&c) {
                    quotes.push((at, c, slashes, AFTER_VALUE.is_match(&self.text[at + 1..])));
                }
                slashes = if c == '\\' { slashes + 1 } else { 0 };
            }
            quotes
        });
        let ends = self.ends.borrow_mut().entry((quote, slashes)).or_insert_with(|| {
            // An escaped quote is part of the value: `\"` in quotes, `\\\"` in `\"`. After an escaped backslash
            // the quote ends the value: `\\"` in quotes.
            let ends = quotes.iter().filter(|(_, c, n, _)| *c == quote && n % (2 * (slashes + 1)) == slashes);
            let mut found = Ends::default();
            for (at, _, _, clear) in ends {
                found.last = Some(*at);
                found.clear.extend(clear.then_some(*at));
            }
            Rc::new(found)
        }).clone();
        let clear = ends.clear.get(ends.clear.partition_point(|at| *at < start)).copied();
        // Without a clear end the last quote counts: a name can have quotes itself.
        let last = || ends.last.filter(|at| *at >= start && !self.text[at + 1..].starts_with(is_name_char));
        clear.or_else(last).map(|at| at - slashes)
    }

    /// The end of the group that begins here.
    fn end_of_group(&self, start: usize) -> Option<usize> {
        let groups = self.groups.get_or_init(|| {
            let mut groups = HashMap::new();
            for (open, close) in GROUPS {
                let mut starts = Vec::new();
                for (at, c) in self.text.char_indices() {
                    if c == open {
                        starts.push(at);
                    } else if c == close {
                        groups.extend(starts.pop().map(|start| (start, at)));
                    }
                }
            }
            groups
        });
        // A bracket in a text in quotes is not the end.
        groups.get(&start).copied().filter(|end| {
            end - start <= 4096 && self.text[start..*end].matches('"').count() % 2 == 0
        })
    }

    /// Where the value is that starts right after a `=` or `:`, which ends at `after`. Without the quotes around
    /// it. `assigned`: the line has `name=value` without spaces, so other values can follow in the same way.
    fn value(&self, after: usize, kind: Kind, assigned: bool, quoted_name: bool) -> Option<Range<usize>> {
        let whole = self.text.trim_end().len();
        let rest = &self.text[after..];
        let from = after + rest.len() - rest.trim_start().len();
        // "ssid= channel=6" has no value. "ssid: Home=5GHz" has one.
        if from >= whole || (assigned && from > after && self.next_name(after) == after) {
            return None;
        }
        let value = &self.text[from..];

        let slashes = value.len() - value.trim_start_matches('\\').len();
        if let Some(quote) = value[slashes..].chars().next().filter(|c| QUOTES.contains(c)) {
            let start = from + slashes + 1;
            // A line that was cut has no closing quote.
            let end = self.end_of_quoted(start, quote, slashes).unwrap_or(whole);
            return (end > start).then_some(start..end);
        }
        // A list or a group: all of it.
        if value.starts_with(GROUPS.map(|(open, _)| open)) {
            let end = self.end_of_group(from).unwrap_or(whole);
            return (end > from + 1).then_some(from + 1..end);
        }
        if let Some(json) = JSON_VALUE.find(value).filter(|_| quoted_name) {
            let end = json.as_str().trim_end_matches([',', '}', ']']).trim_end().len();
            return Some(from..from + end);
        }

        let end = match kind {
            Kind::Text | Kind::HostKey if assigned => self.next_name(from),
            Kind::Text | Kind::HostKey | Kind::Line => whole,
            Kind::Place | Kind::Weak | Kind::Key => self.next_name(from),
            Kind::Code | Kind::CodeOrCount | Kind::Position | Kind::User => {
                let mut end = 0;
                for word in self.text[from..self.next_name(from)].split_inclusive(char::is_whitespace) {
                    let bare = word.trim_matches(|c: char| !c.is_alphanumeric());
                    // "00 11 ab" and "WBA 1C31": the groups of one code.
                    let group = kind != Kind::User
                        && bare.len() <= 17
                        && (bare.contains(|c: char| c.is_ascii_digit()) || (bare.len() == 2 && is_hex(bare)))
                        && bare.chars().all(|c| !c.is_lowercase() || c.is_ascii_hexdigit());
                    if end > 0 && !group {
                        break;
                    }
                    end += word.len();
                }
                from + value[..end].trim_end().trim_end_matches([',', ';', ')', '}', ']']).len()
            }
        };
        (end > from).then_some(from..end)
    }

    /// The places of all values with a sensitive name, in order.
    fn sensitive_values(&self) -> Vec<(Kind, Vec<String>, Range<usize>)> {
        let line = self.text;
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
            let before = &line[done..separator];
            let Some((kind, name)) = sensitive_name(before) else { continue };
            let assigned = &line[separator..after] == "=" && !before.ends_with(char::is_whitespace);
            let quoted_name = before.trim_end().ends_with(['"', '\'']);
            let Some(value) = self.value(after, kind, assigned, quoted_name) else { continue };
            let quoted = line[..value.start].ends_with(QUOTES);
            if !may_stay(kind, &name, &line[value.clone()], &line[value.start..], quoted) {
                (at, done) = (value.end, value.end);
                found.push((kind, name, value));
            }
        }
        found
    }
}

const QUOTES: [char; 3] = ['"', '\'', '`'];
const GROUPS: [(char, char); 2] = [('[', ']'), ('{', '}')];

/// A value that is only what an earlier rule left, or a mask.
static REMOVED: LazyLock<Regex> = LazyLock::new(|| regex(r#"^(?:<[a-z][A-Za-z ]*>|x{5}|[\s.,;:(){}\[\]'"\\*-])*$"#));

/// Words that say that there is no value.
const NO_VALUE: [&str; 16] = [
    "none", "null", "(null)", "nil", "true", "false", "yes", "no", "empty", "(empty)", "unset", "not set", "unknown",
    "(unknown)", "missing", "n/a",
];

static NO_PLACE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"^(?:\d{1,3}(?:\.\d{1,3}){3}(?:[:/ ]|$)|0x[0-9A-Fa-f]{1,16}\b|/[^/\s]+/)"));
static NO_POSITION: LazyLock<Regex> = LazyLock::new(|| regex(r"^\s*[\d.]+\s*(?:ms|us|µs|ns|s|sec|msec)\b"));
/// The type of a USB device: `0x12a8`, `05ac:12a8`.
static USB_TYPE: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)^(?:0x[0-9a-f]{1,4}|(?:0x)?[0-9a-f]{4}:(?:0x)?[0-9a-f]{4})$"));
/// The name of a setting or a button: "Missing key: CPL_SET_ONLY".
static SETTING: LazyLock<Regex> = LazyLock::new(|| regex(r"^(?:KEY_[A-Z0-9_]{1,30}|[A-Z]+(?:_[A-Z]+)+)$"));
/// What this app says about the key of a server. Everything after the checksum is no part of the key.
static CHECKSUM_OF_KEY: LazyLock<Regex> = LazyLock::new(|| regex(r"^(?:expected )?SHA256:[A-Za-z0-9+/]{1,43}=?(?:[^\w+/=]|$)"));
/// The names of the states that a phone or a connection has: "phone: state=running". No name of a person or a
/// network is like one of these.
static STATE: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(^|[\s(\[,;])(?:state|status|kind|mode|type|step|phase|reason|code|error|key|ip|port|slot|session|version)=([^\s=])")
});

/// Whether the value says nothing about anybody. `text` is the line from the value on. `quoted`: the value has quotes
/// around it, so it is really there and not a word about it.
fn may_stay(kind: Kind, name: &[String], value: &str, text: &str, quoted: bool) -> bool {
    let value = value.trim();
    if REMOVED.is_match(value) || (!quoted && value.len() <= 16 && NO_VALUE.contains(&value.to_lowercase().as_str())) {
        return true;
    }
    // Nobody looks through a longer one.
    let known = value.len() <= ENOUGH_BYTES;
    let harmless = |value: &str| known && says_nothing(value);
    let count = value.len() <= 8
        && value.bytes().filter(u8::is_ascii_digit).count() <= 4
        && value.bytes().all(|b| b.is_ascii_digit() || matches!(b, b',' | b';' | b')'));
    match kind {
        Kind::Text | Kind::Line | Kind::Code => false,
        Kind::CodeOrCount => count || USB_TYPE.is_match(value) || harmless(value),
        Kind::Place => NO_PLACE.is_match(value) && harmless(value),
        Kind::Position => name.iter().any(|word| word == "lat") && NO_POSITION.is_match(text),
        Kind::User => count || matches!(value, "root" | "user" | "admin"),
        // Also "HOST_KEY_MISMATCH: expected SHA256:..., head unit presented SHA256:...".
        Kind::HostKey => CHECKSUM_OF_KEY.is_match(value),
        Kind::Key => count || SETTING.is_match(value) || (!quoted && ORDINARY.contains(value)),
        Kind::Weak => harmless(value) || (!quoted && known && says_nothing(&STATE.replace_all(value, "${1}${2}"))),
    }
}

fn without_values(line: &str) -> Cow<'_, str> {
    let values = Line::new(line).sensitive_values();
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

/// The option of a command: ` --ssid `.
static OPTION: LazyLock<Regex> = LazyLock::new(|| regex(r"(?:^|\s)--?[A-Za-z]"));

/// Removes the values of sensitive options: `--ssid Home --passphrase hunter22`. With `=` they are a name and its
/// value like any other. Of the short options only that of `sshpass` is clear: `-p` is a port or a folder too.
fn without_options(line: &str) -> Cow<'_, str> {
    let starts: Vec<usize> = OPTION.find_iter(line).map(|option| option.end() - 1).collect();
    let quotes = QUOTES.map(|quote| line.match_indices(quote).map(|(at, _)| at).collect::<Vec<usize>>());
    // The end of a value in quotes: they close before a space, and the quotes after them come in pairs. If nothing
    // is clear, it is the end of the line.
    let end_of_quoted = |start: usize, quote: char| {
        let quotes = &quotes[QUOTES.iter().position(|q| *q == quote)?];
        let closes = |n: &usize| {
            let after = &line[quotes[*n] + 1..];
            (quotes.len() - n) % 2 == 1 && (after.is_empty() || after.starts_with(char::is_whitespace))
        };
        (quotes.partition_point(|at| *at <= start)..quotes.len()).find(closes).map(|n| quotes[n] + 1)
    };
    let mut out = String::new();
    let mut copied = 0;
    for (n, &start) in starts.iter().enumerate() {
        let Some(space) = line[start..].find(char::is_whitespace).map(|at| start + at).filter(|_| start >= copied) else {
            continue;
        };
        let name = words_of(&line[start..space]);
        let Some(kind) = kind_of(&name).filter(|_| !line[start..space].contains('=')) else { continue };
        // Up to the next option. A value can begin with `-` itself.
        let option = |n: usize| starts.get(n).map_or(line.len(), |at| line[..*at].trim_end_matches('-').len());
        let mut end = option(n + 1);
        if line[space..end].trim().is_empty() && line[end..].len() > 2 && !line[end..].starts_with("--") {
            let short = line[end + 1..].chars().nth(1).is_none_or(char::is_whitespace);
            end = if short { end } else { option(n + 2) };
        }
        let from = space + line[space..].len() - line[space..].trim_start().len();
        let quote = line[from..].trim_start_matches('\\').chars().next().filter(|c| QUOTES.contains(c));
        if let Some(quote) = quote.filter(|_| from < end) {
            let start = from + line[from..].find(quote).unwrap_or(0);
            end = end_of_quoted(start, quote).unwrap_or(line.len());
        }
        let value = line[space..end].trim();
        if !value.is_empty() && !may_stay(kind, &name, value, value, quote.is_some()) {
            out.push_str(&line[copied..from]);
            out.push_str(GONE);
            copied = from + value.len();
        }
    }
    if copied == 0 {
        return Cow::Borrowed(line);
    }
    out.push_str(&line[copied..]);
    Cow::Owned(out)
}

// ---------------------------------------------------------------------------------------------------------
// Words that say nothing about anybody

/// Words of the logs, in small letters. A value or a text in quotes that has only these stays, and none of them is
/// learned as a name. No first name, no surname and no part of an address is here, also not of a Turkish one: "can",
/// "mine", "park". What is missing only costs a hole in a log.
static ORDINARY: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    "
    connect connects connected connecting connection connections disconnect disconnected disconnecting reconnect
    reconnected reconnecting pair paired pairing unpaired plug plugged unplug unplugged replug replugged attach attached
    detach detached find found lost gone missing ready run running start starts started starting stop stops stopped
    stopping end ends ended finished done fail fails failed failing failure error errors warning warnings ok okay wrong
    bad good busy idle wait waits waiting active inactive enable enabled disable disabled on off up down open opened
    opening close closed closing lock locked unlock unlocked allow allowed deny denied refused rejected accepted ignored
    skipped aborted cancelled canceled interrupted suspended resumed pause paused play playing available unavailable
    supported unsupported present absent visible hidden known unknown valid invalid empty full set unset default change
    changed unchanged update updated install installed installing uninstalled remove removed added load loaded loading
    unloaded select selected unselected tick ticked unticked trust trusted untrusted authenticated authorized timeout
    timed out expired late early slow fast online offline alive dead killed crashed crash hung stuck blocked handled
    complete completed incomplete success successful succeeded send sending sent receive receiving received request
    requested requests reply replied answer answered answers response init initialized initializing negotiating
    negotiated handshake discovering discovered discovery scan scanning search searching listen listening transfer
    transferring charge charging charged instead keep keeps kept stay stays stayed try tried again retry retries

    a an the my your our to from of is are was were be been being has have had for with without by and or not none no yes null nil
    any all in into at via over under as it its this that these those there here now then than when while after before
    until since already still only also more most less least too very but if else because so do does did cannot could
    should must new old same other another each both one two three first second third last next previous current true
    false

    usb bluetooth bt ble wifi wi fi wlan eth en ethernet wireless wired cable cables network networks net lan internet
    hotspot access point ap sta channel band security signal address addresses port ports socket link links interface
    interfaces adapter driver bus hub ncm rndis cdc iap hfp hsp dp avrcp sco rfcomm gatt mfi aap aoa adb mtp ptp otg hci
    tcp udp ip ipv dhcp dns mdns http https ssh tls ssl rtp rtsp ssid bssid airplay carplay android auto apple google phone
    phones telephone mobile handset device devices accessory unit units head car vehicle host client server peer remote
    local controller screen display video audio sound stream streams session sessions frame frames buffer codec decoder
    encoder microphone speaker media player music radio tuner navigation nav route menu home button key keys touch knob
    rotary cluster kombi hud camera plugin program programs process processes service services daemon thread task loader
    installer package packages version versions slot slots file files folder folders directory disk memory ram cpu flash
    storage space partition system kernel hardware software firmware module library config configuration configured
    setting settings option options parameter value values type kind mode state states status code id ids number numbers
    index count counter size length total time date clock seconds minute minutes hour hours ms days step steps stage
    phase event events message messages log logs line lines data text name names title user users admin root test tests
    debug info input output read reading write writing written copy copied save saved delete deleted create created reset
    restart restarted restarting reboot rebooted rebooting boot booted power powered supplied supply limit limited
    voltage battery sleep wake standby ignition fix satellites main primary secondary left right back enter guest cancel

    iphone ipad ipod galaxy pixel samsung xiaomi redmi huawei oneplus oppo vivo nokia motorola bmw mini nbt evo cic
    entrynav idrive hmi omap jacinto intel qnx linux native nbtandroidauto aad aacp carplayd entrycarplay iapgate btlink
    hwvideo capture guard screens trace

    enotty eperm enoent eintr eio enxio ebadf eagain enomem eacces efault ebusy eexist exdev enodev enotdir eisdir
    einval enfile emfile efbig enospc espipe erofs epipe edom erange enosys eok eproto etimedout econnrefused econnreset
    econnaborted enotconn eisconn ehostunreach ehostdown enetunreach enetdown eaddrinuse eaddrnotavail enotsup eopnotsupp
    ealready einprogress esrch echild ecanceled eilseq eoverflow enobufs emsgsize enotsock ebadmsg enodata eshutdown
    sigsegv sigbus sigabrt sigkill sigterm sigill sigfpe sigpipe

    von mit und ist auf gefunden verbunden getrennt nicht ile ve
    "
    .split_whitespace()
    .collect()
});

/// The model of a phone, without the name that somebody gave it: "iPhone 16 Pro Max", "iPhone17,3", "Galaxy S24".
static MODEL: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?ix) \b (?:iPhone|iPad|iPod|Android|Galaxy|Pixel|Redmi|Xiaomi|Huawei|OnePlus|Samsung)
        (?: [\ _-]? (?: Pro[\ _-]?Max | \d{1,3},\d{1,2} | (?:SM-)?[A-Z]{0,2}\d{1,3}[A-Z]{0,2} | SE | XR | XS | X | Air | Mini | Pro | Plus
            | Ultra | XL | Note | Fold | Flip | FE | Lite | Edge ) (?-u:\b) )*",
    )
});

/// Places in a network, in memory and in the file system, amounts, versions and the names of keys.
static TECHNICAL: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?x) ^(?:
            \d{1,3}(?:\.\d{1,3}){3}(?::\d{1,5})?
            | 0x[0-9A-Fa-f]{1,16}
            | [+-]?\d{1,6}(?:\.\d{1,3})?(?:ms|us|µs|ns|s|sec|min|h|%|B|[kKMG]i?B|[kMG]?Hz|fps|m|km|V|mA|dBm)
            | /[^/\s]+/\S*
            | v\d{1,3}(?:\.\d{1,4}){1,3} | \d{1,2}(?:\.\d{1,3}){2,3}
            | KEY_[A-Z0-9_]{1,30}
        )$",
    )
});

/// Whether every word is ordinary, technical or a small number. A few numbers together can be a telephone number.
/// "Alice=1" can be the name of a network, and "hunter22=" a secret. For "state=running" see `may_stay`.
fn says_nothing(text: &str) -> bool {
    let text = MODEL.replace_all(text, " ");
    let mut digits = 0;
    text.split_whitespace().all(|word| {
        if word.contains('=') {
            return false;
        }
        // Also what an earlier rule left.
        let word = word.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '/' | '+' | '-' | '%'));
        if matches!(word, "removed" | "name" | "user") || TECHNICAL.is_match(word) {
            return true;
        }
        word.split(|c: char| !c.is_alphanumeric()).filter(|part| !part.is_empty()).all(|part| {
            let letters = part.trim_end_matches(|c: char| c.is_ascii_digit());
            let number = part.len() - letters.len();
            digits += if letters.is_empty() { number } else { 0 };
            // "wlan0", "iap2"
            let ordinary = || letters.chars().count() == 1 || ORDINARY.contains(letters.to_lowercase().as_str());
            digits <= 4 && number <= 4 && (letters.is_empty() || ordinary())
        })
    })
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
const OWNED: &str = "iPhone|iPad|iPod|Galaxy|Pixel|phone|Handy|telefon|Samsung|Xiaomi|Redmi|Huawei|OnePlus|MacBook|AirPods|BMW|MINI|Rolls-Royce";
/// The names of secrets in a sentence: "passphrase from /x/wfd: 'home1234'", "the link key is ...".
const SECRET_NAME: &str = concat!(
    "passw(?:or[dt]|d)|passphrase|kennwort|passkey|passcode|(?:^|[^a-z0-9])(?:pass|pwd|psk|pin|secret|token|credentials?",
    "|(?:pin|setup|pair|pairing|access|verification|confirmation)[ _-]?code",
    "|(?:pre[ _-]?shared|link|auth|api|private|public|shared|secret|access|session|pairing|pair|encryption|master|network",
    "|wep|wifi|wpa|security|aes)[ _-]?key)",
);
/// Whether this word next to a name can belong to it.
fn part_of_a_name(word: &str) -> bool {
    !word.is_empty() && !word.contains(['<', '>']) && !ORDINARY.contains(word.to_lowercase().as_str())
}

/// Not without an end where a match can be refused: the search then starts again one letter later, and a long text
/// would take too long.
/// Applied to every line, in this order.
static RULES: LazyLock<Vec<Step>> = LazyLock::new(|| {
    vec![
        // The folder of a user, also of another one than who runs this app. A name can have spaces.
        with(
            r#"(?i)([\\/](?:Users|home|Documents and Settings)[\\/]+)(?:[^\\/"':;,<>|]{1,64}([\\/])|[^\\/\s"':;,)<>]+)"#,
            "${1}<user>${2}",
        ),
        // A hex dump can hold any of the things below, and nobody sees it there. The text column follows it.
        // The start of the word is in the pattern: a match goes up to the end of the line, so refusing it would
        // cost that each time.
        with(
            r"(?i)(^|[^\p{Alphabetic}\pN]|\\[nrt])(?:0x)?(?:[0-9a-f]{8}|[0-9a-f]{4}|[0-9a-f]{2})(?:[ \t,:]{1,3}(?:0x)?(?:[0-9a-f]{8}|[0-9a-f]{4}|[0-9a-f]{2})){7,}\b.*$",
            "${1}<hex removed>",
        ),
        // The last row of such a dump can be short, and still be a name.
        with(r"(?i)^\s{6,}[0-9a-f]{2}(?: [0-9a-f]{2}){0,15}\s*$", "        <hex removed>"),
        // Keys in files and in the form of SSH. A checksum has the name of its file on the same line.
        when(r"(^|\s)([A-Za-z0-9+][A-Za-z0-9+/]{39,}={0,2})\s*$", |c| {
            // Not a long path or name.
            let mixed = [char::is_uppercase, char::is_lowercase, char::is_numeric].iter().all(|kind| c[2].contains(*kind));
            mixed.then(|| format!("{}<key removed>", &c[1]))
        }),
        with(r"\b((?:ssh-|ecdsa-|sk-)[a-z0-9@.-]+\s+)[A-Za-z0-9+/]{16,}=*", "${1}<key removed>"),
        with(r"(?i)(key[^\w<]{1,3})[a-z0-9+/]{16,}=*", "${1}<removed>"),
        // The checksum of the key of a head unit stays.
        when(r"(?i)((?:^|[^a-z0-9])([a-z0-9]*)[ _-]?key[^\w<]{1,3})sha256:[a-z0-9+/]{16,}=*", |c| {
            let server = ["", "host", "ssh", "unit"].contains(&c[2].to_lowercase().as_str());
            (!server).then(|| format!("{}{GONE}", &c[1]))
        }),
        Step::Own(without_ipv6),
        // Addresses of Bluetooth, Wi-Fi and network devices, also as BlueZ writes them.
        with(r"(?i)[0-9a-f]{1,2}(?::[0-9a-f]{1,2}){5,}", "<address removed>"),
        words(with(r"(?i)[0-9a-f]{2}(?:[- ][0-9a-f]{2}){5}", "<address removed>")),
        words(with(r"(?i)[0-9a-f]{2}(?:_[0-9a-f]{2}){5,15}", "<address removed>")),
        words(with(r"(?i)[0-9a-f]{4}\.[0-9a-f]{4}\.[0-9a-f]{4}", "<address removed>")),
        with(r"(?i)(mac|bssid|bdaddr|bt_?addr|hwaddr|ethaddr|device_?id|address|phone)(\W{0,4})[0-9a-f]{12}\b", "${1}${2}<address removed>"),
        // Ids: a UUID is the same in every car only when it names a Bluetooth service.
        words(when(r"(?i)[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}", |c| {
            (!SERVICES.iter().any(|end| c[0].to_ascii_lowercase().ends_with(end))).then(|| "<id removed>".into())
        })),
        words(with(r"(?i)[0-9a-f]{8}-[0-9a-f]{16}", "<id removed>")),
        Step::Own(without_ids),
        // VIN: with a label also its short form. Without one see `without_ids`.
        words(when(r"(?i)(vin\d{0,2}|fin|fahrgestell\w{0,12}|chassis(?:[ _-]?(?:no|number|nr))?)(\W{1,4})([a-z0-9]{5,17})", |c| {
            has_digit(&c[3]).then(|| format!("{}{}<VIN removed>", &c[1], &c[2]))
        })),
        // The car's own name ends in the last five of its VIN.
        words(when(r"(?i)((?:BMW|MINI|Rolls-Royce)[ _-]?)([a-hj-npr-z0-9]{5})", |c| {
            (c[2].bytes().filter(u8::is_ascii_digit).count() >= 3).then(|| format!("{}xxxxx", &c[1]))
        })),
        // Serial numbers without `=` or `:`.
        words(when(
            r#"(?i)(serial(?:[ _-]?(?:number|no|nr))?|s/n|udid|unique ?device ?id|ecid|imei|imsi|iccid|msisdn|host ?id|device_?id|identity)("?\s*#?\s*"?)([0-9a-z][0-9a-z._:-]{4,120})"#,
            |c| (has_digit(&c[3]) && !USB_TYPE.is_match(&c[3])).then(|| format!("{}{}{GONE}", &c[1], &c[2])),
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
        // What has quotes: see `without_quoted`.
        with(&format!(r#"(?i)((?:{SECRET_NAME}) is )[^\s"'`<]\S*"#), "${1}<removed>"),
        with(
            &format!(r#"(?i)((?:{SECRET_NAME}) (?:from|for|of|in)\b[^:=]{{0,60}}[:=]\s*)[^\s"'`<].*$"#),
            "${1}<removed>",
        ),
        with(r"(?i)\b(PIN\b[^:=]{0,60}[:=]\s*)\d{4,}", "${1}<removed>"),
        Step::Own(without_options),
        with(r#"(?i)\b(sshpass\s+-p\s*)(?:'[^']*'|"[^"]*"|[^\s'"<]\S*)"#, "${1}<removed>"),
        when(r"<([A-Za-z][\w:.-]*)([^<>]*)>([^<>]+)</", |c| {
            let name = words_of(&c[1]);
            let goes = kind_of(&name).is_some_and(|kind| !may_stay(kind, &name, &c[3], &c[3], false));
            goes.then(|| format!("<{}{}>{GONE}</", &c[1], &c[2]))
        }),
        // Names of phones, with the name of a person in them. mDNS names a phone without quotes.
        with(r"(?i)\b(mdns: iPhone's )[^:<]+:", "${1}<name>:"),
        Step::Own(without_owners),
        words(when(
            &format!(r"(?i)({OWNED}) (von|van|de|di|da|of) (?:(?:der|den|la) )?([\p{{L}}\d.'’-]+)((?: [\p{{L}}\d.'’-]+){{0,2}})"),
            |c| {
                let after: Vec<&str> = c[4].split(' ').filter(|word| !word.is_empty()).collect();
                let name = after.iter().position(|word| !part_of_a_name(word)).unwrap_or(after.len());
                let rest: String = after[name..].iter().map(|word| format!(" {word}")).collect();
                Some(format!("{} {} {NAME}{rest}", &c[1], &c[2]))
            },
        )),
    ]
});

static OWNED_THING: LazyLock<Regex> = LazyLock::new(|| regex(&format!(r"(?i)['’`´]\p{{L}}{{0,4}}\s{{1,3}}(?:{OWNED})")));
static NAMED_HOST: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)-(?:iPhone|iPad|Galaxy|Pixel|Handy|MacBook)"));

/// Names in front of what belongs to somebody: "Bob Smith's iPhone", "Ahmet'in telefonu", "Bob-Smiths-iPhone".
fn without_owners(line: &str) -> Cow<'_, str> {
    let is_letter = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-');
    let mut places: Vec<Range<usize>> = Vec::new();
    for thing in OWNED_THING.find_iter(line) {
        let before = &line[..thing.start()];
        let mut start = before.trim_end_matches(is_letter).len();
        // "the car's BMW gateway"
        if !part_of_a_name(&before[start..]) {
            continue;
        }
        for _ in 0..3 {
            let Some(rest) = line[..start].strip_suffix(' ') else { break };
            let word = rest.trim_end_matches(is_letter).len();
            if !part_of_a_name(&rest[word..]) {
                break;
            }
            start = word;
        }
        // The space stays.
        let end = thing.start() + thing.as_str().find(char::is_whitespace).unwrap_or(0);
        places.push(start..end);
    }
    let mut from = 0;
    for host in NAMED_HOST.find_iter(line) {
        let start = from + line[from..host.start()].trim_end_matches(|c: char| c.is_alphanumeric() || c == '-').len();
        if line[start..host.start()].split('-').any(part_of_a_name) {
            places.push(start..host.start());
        }
        from = host.start();
    }
    if places.is_empty() {
        return Cow::Borrowed(line);
    }
    places.sort_by_key(|place| place.start);
    let mut out = String::with_capacity(line.len());
    let mut copied = 0;
    for place in places {
        if place.start >= copied {
            out.push_str(&line[copied..place.start]);
            out.push_str(NAME);
            copied = place.end;
        }
    }
    out.push_str(&line[copied..]);
    Cow::Owned(out)
}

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
            // "peer:fe80::1" and "from fe80::1: down" have a colon that is not part of the address. An address
            // has at most eight of them.
            let starts = std::iter::once(0).chain(colons.iter().map(|at| at + 1)).enumerate();
            let ends: Vec<usize> = colons.iter().copied().chain([text.len()]).collect();
            let ways = starts.flat_map(|(n, start)| ends.iter().skip(n).take(9).rev().map(move |end| (start, *end)));
            ways.into_iter().find_map(|(start, end)| {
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
    let checksum = CHECKSUM.find(line).map_or(usize::MAX, |word| word.end());
    while let Some(first) = line[start..].find(|c: char| c.is_ascii_alphanumeric()).map(|n| start + n) {
        let end = line[first..].find(|c: char| !c.is_ascii_alphanumeric()).map_or(line.len(), |n| first + n);
        start = end;
        // `\nWBA...` in a text that a program has escaped.
        let escaped = line[..first].ends_with('\\') && line[first..end].starts_with(['n', 'r', 't']);
        let first = first + escaped as usize;
        for (place, instead) in ids_in(checksum <= first, &line[..first], &line[first..end], &line[end..]) {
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

/// The places in `run`, letters and digits without a gap. `before` and `after`: the rest of the line. `checksum`:
/// the line says before it that it is about one.
fn ids_in(checksum: bool, before: &str, run: &str, after: &str) -> Vec<(Range<usize>, &'static str)> {
    // Shorter ones are names, numbers and versions.
    if run.len() < 10 {
        return Vec::new();
    }
    let digits = run.strip_prefix("0x").or(run.strip_prefix("0X")).unwrap_or(run);
    if is_hex(digits) && digits.len() >= 20 {
        // A checksum of a file is no secret, and reports need it. `md5sum` writes "0123...  name".
        let listed = before.trim().is_empty() && (after.starts_with("  ") || after.starts_with(" *"));
        let checksum = [32, 40, 64, 128].contains(&digits.len()) && (listed || checksum);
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

static SECRET: LazyLock<Regex> = LazyLock::new(|| regex(&format!("(?i)(?:{SECRET_NAME})(?:[^a-z]|$)")));

/// The place of a value where an earlier rule left nothing: `pin=`, `"pin": "`, `pin is ` and `--pin `.
static SECRET_GONE: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"(?:[:=]|\bis|--?[A-Za-z][A-Za-z0-9_-]{0,60})\s*\\*["'`]?<removed>"#));

/// Names of phones and networks that stand in quotes, or in the line of carplayd that names a phone.
static NAMED: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    vec![
        regex(r#"(device connected) name="(.+)" model=""#),
        regex(
            r#"(?i)(?-u:\b)(iphone|ipad|phone|device|name|ssid|access point|wi-?fi|named|announced)["']?\s{0,2}[=:]?\s{0,2}["']([^"'<>\n]{3,64})["']"#,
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

/// So many names are learned. More are no names, and `clean` removes them all the same where a line says what they
/// are.
const MAX_NAMES: usize = 2000;

/// Names to find, all in one pass over a text: a tree of letters. It takes at most as many steps for a place in the
/// text as the longest name has letters.
#[derive(Default)]
struct Names {
    /// For every node the next letters in order, with their nodes.
    next: Vec<Vec<(char, usize)>>,
    /// What to write in place of the name that ends at a node.
    instead: Vec<Option<&'static str>>,
    count: usize,
}

/// Capital and small letters are the same, and so are the four letters that Turkish has for I.
fn same_letter(c: char) -> char {
    match c {
        'a'..='z' => c,
        'I' | 'İ' | 'ı' => 'i',
        _ => c.to_lowercase().next().unwrap_or(c),
    }
}

/// Whether the text at `place` counts as the name. A user called "bmw" must not cut "bmwx", but a long value is no
/// accident: a password goes even if something is written directly next to it.
fn stands_alone(text: &str, place: &Range<usize>) -> bool {
    let found = &text[place.clone()];
    found.chars().count() >= 8
        || ((!found.starts_with(char::is_alphanumeric) || begins_word(&text[..place.start]))
            && (!found.ends_with(char::is_alphanumeric) || ends_word(&text[place.end..])))
}

impl Names {
    fn add(&mut self, name: &str, instead: &'static str) {
        if self.next.is_empty() {
            self.next.push(Vec::new());
            self.instead.push(None);
        }
        let mut node = 0;
        for c in name.chars().map(same_letter) {
            node = match self.next[node].binary_search_by_key(&c, |next| next.0) {
                Ok(at) => self.next[node][at].1,
                Err(at) => {
                    let new = self.next.len();
                    self.next[node].insert(at, (c, new));
                    self.next.push(Vec::new());
                    self.instead.push(None);
                    new
                }
            };
        }
        if self.instead[node].is_none() {
            self.instead[node] = Some(instead);
            self.count += 1;
        }
    }

    /// The end of the longest name that begins at `start`.
    fn longest_at(&self, text: &str, start: usize) -> Option<(usize, &'static str)> {
        let mut node = 0;
        let mut found = None;
        for (at, c) in text[start..].char_indices() {
            let Ok(next) = self.next[node].binary_search_by_key(&same_letter(c), |next| next.0) else { break };
            node = self.next[node][next].1;
            let end = start + at + c.len_utf8();
            if let Some(instead) = self.instead[node].filter(|_| stands_alone(text, &(start..end))) {
                found = Some((end, instead));
            }
        }
        found
    }

    fn remove_from<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.count == 0 {
            return Cow::Borrowed(text);
        }
        let mut out = String::new();
        let mut copied = 0;
        for (start, _) in text.char_indices() {
            if start < copied {
                continue;
            }
            if let Some((end, instead)) = self.longest_at(text, start) {
                out.push_str(&text[copied..start]);
                out.push_str(instead);
                copied = end;
            }
        }
        if copied == 0 {
            return Cow::Borrowed(text);
        }
        out.push_str(&text[copied..]);
        Cow::Owned(out)
    }
}

/// Removes personal data from texts that belong together.
pub struct Redactor {
    /// Exactly as they are.
    secrets: Vec<String>,
    names: Names,
}

impl Redactor {
    /// Knows the folder and the name of the user of this computer.
    pub fn new() -> Self {
        Self::for_user(dirs::home_dir().and_then(|home| home.to_str().map(str::to_string)))
    }

    fn for_user(home: Option<String>) -> Self {
        let mut known = Self { secrets: Vec::new(), names: Names::default() };
        // `HOME` can end with a slash.
        let home = home.unwrap_or_default();
        let home = home.trim_end_matches(['/', '\\']);
        // One letter would tear every text apart.
        if home.chars().count() >= 2 {
            // As it stands in a message, and as Rust's `{:?}` and JSON write it on Windows.
            for home in [home.replace('\\', "\\\\"), home.replace('\\', "/"), home.to_string()] {
                known.names.add(&home, "~");
            }
            known.add_name(home.rsplit(['/', '\\']).next().unwrap_or_default(), "<user>");
        }
        known
    }

    fn add_name(&mut self, name: &str, instead: &'static str) {
        let name = name.trim();
        if name.chars().count() >= 3 && self.names.count < MAX_NAMES && !says_nothing(name) {
            self.names.add(name, instead);
        }
    }

    /// The password of the head unit, which the app knows.
    pub fn add_secret(&mut self, secret: &str) {
        if secret.trim().chars().count() >= 2 {
            self.secrets.push(secret.to_string());
        }
    }

    /// Collects the names of phones, people and networks, so that they also go where no rule sees them.
    pub fn learn(&mut self, text: &str) {
        let text = without_terminal_commands(text);
        for line in text.lines().filter(|line| line.len() <= MAX_LINE_BYTES) {
            for found in NAMED.iter().flat_map(|pattern| pattern.captures_iter(line)) {
                // A program, a file or a state has a name too: only what looks like one of a person or a phone.
                let any = ["name", "device", "named", "announced"].contains(&found[1].to_lowercase().as_str());
                if !any || found[2].contains(|c: char| c.is_uppercase() || !c.is_ascii() || matches!(c, ' ' | '\'')) {
                    self.learn_name(&found[2]);
                }
            }
            for (kind, words, value) in Line::new(line).sensitive_values() {
                // The name of a computer is also a folder or a program.
                let names_somebody = words.iter().any(|word| {
                    ["ssid", "essid", "name", "caller", "contact", "owner"].iter().any(|name| word.ends_with(name))
                });
                if kind == Kind::Text && names_somebody && !words.iter().any(|word| word == "host") {
                    let value = &line[value];
                    self.learn_name(value);
                    // Something else can follow it in the same line.
                    let first = start_of(value, ENOUGH_BYTES).split([',', ';']).next().unwrap_or_default();
                    self.learn_name(&first[..NEXT_NAME.find(first).map_or(first.len(), |next| next.start())]);
                }
            }
        }
    }

    fn learn_name(&mut self, name: &str) {
        let name = name.trim_matches(['"', '\'', ',', ';', ' ']);
        // A path, a number or a setting of a package, or more than the name.
        let more = || STATE.is_match(name) || NEXT_NAME.is_match(name);
        if name.contains(['/', '<', '>']) || !name.contains(char::is_alphabetic) || name.len() > 64 || more() {
            return;
        }
        for owner in OWNER.iter().filter_map(|pattern| pattern.captures(name)) {
            self.add_name(&owner[1], NAME);
        }
        self.add_name(name, NAME);
    }

    /// The text without personal data, and without anything that a terminal would obey.
    pub fn clean(&self, text: &str) -> String {
        let mut text = without_terminal_commands(text);
        for secret in &self.secrets {
            text = without_secret(&text, secret);
        }
        let text = self.names.remove_from(&text);
        let mut out = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            let body = line.trim_end_matches(['\n', '\r']);
            out.push_str(&clean_line(body));
            out.push_str(&line[body.len()..]);
        }
        printable(&out)
    }
}

fn without_secret(text: &str, secret: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (start, _) in text.match_indices(secret) {
        if stands_alone(text, &(start..start + secret.len())) {
            out.push_str(&text[copied..start]);
            out.push_str(GONE);
            copied = start + secret.len();
        }
    }
    out.push_str(&text[copied..]);
    out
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
    if PERSONAL.is_match(&line) || SECRET.is_match(&line) {
        for quote in QUOTES {
            line = without_quoted(&line, quote);
        }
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

/// Removes everything from the first to the last quote of a line: a name can have quotes itself.
/// Paths, ordinary words, sensitive names of JSON and what a rule has already replaced stay. After the name of a
/// secret only the last two do.
fn without_quoted(line: &str, quote: char) -> String {
    let is_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    // An apostrophe stands in a word; a quote opens before a word or closes after it.
    let quotes: Vec<usize> = line.match_indices(quote).map(|(at, _)| at).collect();
    let opens = |at: &usize| !is_word(line[..*at].chars().next_back());
    let closes = |at: &usize| !is_word(line[at + 1..].chars().next());
    // One word after a slash can be a password, so a path has two.
    let secrets: Vec<usize> = SECRET.find_iter(line).map(|name| name.end() - 1).collect();
    // The secret has already gone, or another name follows with its own value.
    let mut others: Vec<usize> = SECRET_GONE.find_iter(line).map(|gone| gone.end()).collect();
    others.extend(NEXT_NAME.find_iter(line).map(|name| name.start()));
    others.sort_unstable();
    let is_secret = |open: usize| {
        let name = secrets.partition_point(|at| *at <= open).checked_sub(1).map(|n| secrets[n]);
        name.is_some_and(|name| others.partition_point(|at| *at < name) == others.partition_point(|at| *at < open))
    };
    let harmless = |open: usize, inside: &str| REMOVED.is_match(inside) || (!is_secret(open) && says_nothing(inside));
    let is_key = |inside: &str, after: &str| {
        inside.len() <= 80 && after.trim_start().starts_with([':', '=']) && kind_of(&words_of(inside)).is_some()
    };
    let mut rest = quotes.iter().copied();
    while let Some(open) = rest.by_ref().find(opens) {
        match rest.by_ref().find(closes) {
            Some(close) if harmless(open, &line[open + 1..close]) || is_key(&line[open + 1..close], &line[close + 1..]) => {}
            Some(_) => {
                let last = quotes.iter().copied().rfind(closes).unwrap_or(line.len());
                // One more can begin after them in a line that was cut.
                let cut = quotes[quotes.partition_point(|at| *at <= last)..].iter().copied().find(opens);
                let (end, tail) = match cut.filter(|cut| !harmless(*cut, &line[cut + 1..])) {
                    Some(cut) => (cut + 1, GONE),
                    None => (line.len(), ""),
                };
                return format!("{}{GONE}{}{tail}", &line[..=open], &line[last..end]);
            }
            // A line that was cut has no closing quote.
            None if harmless(open, &line[open + 1..]) => break,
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
            ("hotspot 'Rolls-Royce AB123' is on", "AB123"),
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
        // A value that looks like a name and its value itself
        ("password: MyPass=123", &["MyPass", "123"]),
        ("passphrase = foo=bar123", &["foo", "bar123"]),
        ("ssid: Home=5GHz", &["Home", "5GHz"]),
        ("ssid: My Home=5GHz", &["My", "Home", "5GHz"]),
        ("pin_code: p=9876", &["p=", "9876"]),
        (r#"api_key = "a=hunter22""#, &["hunter22"]),
        (r#"auth_key: "k=hunter22""#, &["hunter22"]),
        ("Cookie: session_id=supersecret999", &["session", "supersecret999"]),
        ("Set-Cookie: a=b; id=supersecret999", &["supersecret999"]),
        ("cookie=a=b; id=supersecret999", &["supersecret999"]),
        (r#"Authorization: Digest username="bob", response="hunter22", n=1"#, &["bob", "hunter22"]),
        (r#""ssids": ["a]b", "Work"], "n": 2"#, &["Work"]),
        // Options of a command, also one after the other
        ("tool --ssid HomeWiFi --passphrase SuperSecret --ok", &["HomeWiFi", "SuperSecret"]),
        ("tool -ssid 'Home WiFi' -psk \"Super Secret\" -v", &["Home", "WiFi", "Super", "Secret"]),
        ("tool --ssid=HomeWiFi --passphrase=SuperSecret --ok", &["HomeWiFi", "SuperSecret"]),
        ("tool --passphrase -hunter22 --ok", &["hunter22"]),
        ("tool --vin V123456 --user bob --phone alice --lat 51.5", &["V123456", "bob", "alice", "51.5"]),
        ("sshpass -p hunter22 ssh root@169.254.199.99", &["hunter22"]),
        ("sshpass -p 'hunter 22' ssh root@169.254.199.99", &["hunter", "22"]),
        // Words that often have a harmless value
        ("address: 42 Baker Street, London", &["42", "Baker", "London"]),
        ("address: home=42 Baker Street", &["42", "Baker"]),
        ("addr=123 Main St", &["123", "Main", "St"]),
        ("address: lindenweg 7, bonn", &["linden", "7", "bonn"]),
        ("phone: alice", &["alice"]),
        ("phone: iPhone (Alice)", &["Alice"]),
        ("phone: Galaxy S24 Alice", &["Alice"]),
        ("phone=iPhone_Alice", &["Alice"]),
        ("phone: iPhone Max", &["Max"]),
        ("phone: 0532 123 45", &["0532", "123", "45"]),
        ("call: alice", &["alice"]),
        ("contacts: alice, bob", &["alice", "bob"]),
        ("key: hunter22", &["hunter22"]),
        ("mac_addr=12 34 56 ab cd ef", &["56 ab", "cd ef"]),
        ("vin7 V123456", &["V123456"]),
        // The checksum of the key of a head unit stays, any other not
        ("bt_key=SHA256:ccBSjAKu0zGcw8z2GuJpODkfbHkHFg+6hJRdU9HjB2Q", &["ccBS", "jB2Q"]),
        ("bt_key SHA256:ccBSjAKu0zGcw8z2GuJpODkfbHkHFg+6hJRdU9HjB2Q", &["ccBS", "jB2Q"]),
        ("host_key=hunter22", &["hunter22"]),
        ("linkkey+0123456789abcdefghijklmnopqrstuvwxyz", &["0123", "wxyz"]),
        // Turkish names, and hosts
        ("connected to Ahmet'in telefonu", &["Ahmet"]),
        ("Mehmet'in telefonu bağlandı", &["Mehmet"]),
        ("Ayşe Yılmaz’ın Telefonu", &["Ayşe", "Yılmaz"]),
        ("host Bobs-iPhone2.local", &["Bob"]),
        // Titles of a terminal that a program wrote as text
        (r"\x1b]0;Bobs phone\x07 up", &["Bobs"]),
        (r"\033]0;Bobs phone\007 up", &["Bobs"]),
        (r"\e]0;Bobs phone\a up", &["Bobs"]),
        (r"^[]0;Bobs phone^G up", &["Bobs"]),
        (r"\x1b]0;Bobs phone", &["Bobs"]),
        (r"pass\x1b]0;x\x07word=hunter22", &["hunter22"]),
        (r"ssid=\033]8;;x\033\\Home\033]8;;\033\\", &["Home"]),
        // A `=` in a name or in a secret
        ("device connected name=\"Alice=1\" model=\"iPhone15,3\"", &["Alice"]),
        ("wifi: access point \"Bobs=5GHz\" up on channel 40", &["Bobs", "5GHz"]),
        ("wifi: access point \"Home=5GHz\" up on channel 40", &["Home", "5GHz"]),
        ("wifi: access point \"state=ready\" up on channel 40", &["state"]),
        ("airplay: iPhone \"Alice=1\" (iPhone17,3)", &["Alice"]),
        ("[BluetoothManager] SDK: phone 'Bob=1' 12:34:56:ab:cd:ef is connected over Bluetooth", &["Bob"]),
        ("phone: Alice=1", &["Alice"]),
        ("phone: home=ready", &["home"]),
        ("phone: state=ready=Alice", &["Alice"]),
        ("address: BakerStreet=42", &["Baker", "42"]),
        ("identity=MDEyMzQ1Njc4OWFiY2RlZg=", &["MDEy"]),
        ("identity=MDEyMzQ1Njc4OWFiY2RlZg==", &["MDEy"]),
        ("bt_key=YWJjZGVm=", &["YWJj"]),
        ("pass=MyPass=123", &["MyPass", "123"]),
        ("phone \"Bob\" and \"Alice", &["Bob", "Alice"]),
        // A place that begins like an address in a network
        ("road: 10.0.0.2 Lindenweg", &["Linden"]),
        // What a code or an option in quotes has in it
        ("mac_addr=12 34 56 ab cd ef, state=up", &["56 ab", "ef"]),
        ("mac_addr: 12 34 56 ab cd ef; up", &["56 ab", "ef"]),
        ("tool --passphrase 'my -secret' --ok", &["my", "secret"]),
        ("tool --passphrase \"it's --a secret\" --ok 'x'", &["it", "secret"]),
        (r#"tool --passphrase "a \" -secret" --ok"#, &["secret"]),
        ("tool --passphrase 'my -secret", &["my", "secret"]),
    ];

    /// What stands after the name of a secret goes, also if it has only ordinary words or looks like a path or a
    /// number. In quotes it goes even if it says that there is none.
    /// Lines as the iDrive 4 package wrote them up to 1.7.6. All made up.
    #[test]
    fn the_logs_of_an_iphone_name_nobody() {
        let text = concat!(
            "      iap2: wireless CarPlay (51 bytes):\n        00 16 00 00 30 30 3a 31 31 3a\n        32 32 3a 33 33 00\n        41 6c 69\n        5a\n",
            "   30.664 iap2: wireless CarPlay available: yes\n",
            "   89.368 airplay: pair-setup M5: iPhone 00000000-0000-0000-0000-0011223344ab paired\n",
            "   89.886 airplay: SETUP {name: \"Eve \"E\" Doe\", osName: \"iPhone OS\", sessionUUID: \"F3D9AD64-1111\"}\n",
            "   89.886 airplay: iPhone \"Eve \"E\" Doe\" (iPhone16,2, 00:11:22:33:44:ab)\n   10.000 usb: NCM MAC address 0011223344ab\n",
            "   10.200 airplay: connection from [fe80::211:22ff:fe33:44ab]:50123\n",
            "type=8\ndist_m=420\nroad=Long Street\nroad2=Short Lane\ntitle=A Song\nartist=A Singer\nalbum=A Record\n",
            "[cluster] street 'Long 'Old' Street', distance '400'\n",
            "[cluster] big arrow: type 8 (420 m) exit 0, next: type 7 'Short Lane'\n",
        );
        let clean = clean(text);
        for private in [
            "30 30", "32 32", "41 6c", " 5a", "0011223344", "11:22", "211:22ff", "Eve", "Doe", "F3D9AD64", "Long", "Old", "Short", "Song",
            "Singer", "Record",
        ] {
            assert!(!clean.contains(private), "{private} in {clean}");
        }
        for useful in ["wireless CarPlay (51 bytes)", "available: yes", "iPhone16,2", "type=8\ndist_m=420\n", "big arrow: type 8 (420 m) exit 0"] {
            assert!(clean.contains(useful), "{useful} not in {clean}");
        }
    }

    #[test]
    fn a_secret_is_never_judged() {
        let labels = [
            "password", "passphrase", "wifi_passphrase", "passkey", "psk", "PIN", "pass", "secret", "token", "link key", "api_key",
            "bt_key", "aa-key", "setup code",
        ];
        let mut leaks = Vec::new();
        for value in ["home1234", "my carplay", "/a/hunter22", "0x1234567890abcdef", "hunter22=", "state=ready", "MY_HOME", "home", "none"] {
            for label in labels {
                let mut lines: Vec<String> = Vec::new();
                for quote in ['"', '\'', '`'] {
                    let quoted = format!("{quote}{value}{quote}");
                    lines.extend([
                        format!("{label}={quoted} a=1"), format!("{label}: {quoted}, a=1"), format!("the {label} = {quoted}"),
                        format!("\"{label}\": {quoted}, \"step\": \"ready\""), format!("tool --{label} {quoted} --ok"),
                    ]);
                    // Without `=` or `:` only a word that is clear in a sentence counts.
                    if !["bt_key", "aa-key"].contains(&label) {
                        lines.extend([
                            format!("{label} from /x/wfd: {quoted} (decoded, 8 chars"), format!("the {label} is {quoted} now"),
                            format!("a phone with the {label} {quoted}"), format!("{label} for \"Bobs net\" {quoted}"),
                        ]);
                    }
                }
                if value != "none" {
                    lines.extend([
                        format!("{label}={value}"), format!("{label}: {value}"), format!("<{label}>{value}</{label}>"),
                        format!("tool --{label} {value} --ok"),
                    ]);
                    if !["bt_key", "aa-key"].contains(&label) {
                        lines.push(format!("{label} from /x/wfd: {value} (decoded, 8 chars"));
                    }
                }
                // An option and a tag of XML have no spaces.
                for line in lines.iter().filter(|line| !(label.contains(' ') && line.contains(['<', '-']))) {
                    let cleaned = clean(line);
                    let left = cleaned.replace(label, "").replace("a phone", "");
                    if left.contains(value) || value.split(' ').any(|word| left.contains(word)) {
                        leaks.push(format!("{line} -> {cleaned}"));
                    }
                    assert_eq!(clean(&cleaned), cleaned, "cleaned again");
                }
            }
        }
        assert!(leaks.is_empty(), "{} of them: {:#?}", leaks.len(), &leaks[..leaks.len().min(30)]);
    }

    /// Nobody looks through a very long value, so nothing is said about it.
    #[test]
    fn a_long_value_is_not_judged_by_its_start() {
        let long = "connected ".repeat(13);
        for name in ["phone", "title", "host_key", "x_key"] {
            let cleaned = clean(&format!("{name}: {long}Alice"));
            assert_eq!(cleaned, format!("{name}: {GONE}"));
        }
        assert_eq!(clean(&format!("phone: state=ready, {}Alice", &long[..115])), format!("phone: {GONE}"));
        assert_eq!(clean(&format!("road: /x/y {long}Lindenweg")), format!("road: {GONE}"));
        let short = format!("phone: {}", long.trim_end().split_at(99).0);
        assert_eq!(clean(&short), short);
    }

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
            "HOST_KEY_MISMATCH: expected SHA256:abc, head unit presented SHA256:def. Aborted before sending password.",
            "SSH connected (host key: SHA256:ccBSjAKu0zGcw8z2GuJpODkfbHkHFg+6hJRdU9HjB2Q). Probing unit...",
            "Enable 'USB cable instead of wireless' in the iDrive Android Auto menu before starting.",
            // States of what often has a name
            "phone: connected",
            "phone 'disconnected', wifi \"down\", device \"native_service\" failed",
            "phone: iPhone 16 Pro Max (iPhone17,3)",
            "phone=Galaxy S24 Ultra state=ready",
            "phone: state=running kind=carplay",
            "address: 169.254.199.99:22, 0x7f0012345678, /dev/shmem/x",
            "ioctl call: ENOTTY",
            "gps: no fix",
            "USB device_id=0x12a8",
            "usb device_id 0x12a8, deviceId: 05ac:12a8",
            "Missing key: CPL_SET_ONLY",
            "tool --verbose --port 22 --address 169.254.199.99 -p 31 --user root",
            "tool --passphrase --verbose",
            "ssid= channel=6",
            "password= user=root",
            "phone: state=ready kind=carplay, (status=7)",
            "phone: key=home",
            "password='' step='ready'",
            "the password was wrong, state='ready'",
            "HOST_KEY_MISMATCH: expected SHA256:ccBSjAKu0zGcw8z2GuJpODkfbHkHFg+6hJRdU9HjB2Q, head unit presented SHA256:ddBSjAKu0zGcw8z2GuJpODkfbHkHFg+6hJRdU9HjB2Q. Aborted before sending password.",
            "",
            "\r",
            "",
        ] {
            assert_eq!(clean(line), line);
        }
        assert_eq!(clean("a\r\nssid=x\r\n\nb"), "a\r\nssid=<removed>\r\n\nb");
        // Only the value goes, and what follows it stays.
        for (line, expected) in [
            (r#"{"secret": "hunter22\\", "step": "ready"}"#, r#"{"secret": "<removed>", "step": "ready"}"#),
            (r#"{"secret": "hunter\"22", "step": "ready"}"#, r#"{"secret": "<removed>", "step": "ready"}"#),
            (r#"{\"secret\": \"hunter22\\\\\", \"step\": \"ready\"}"#, r#"{\"secret\": \"<removed>\", \"step\": \"ready\"}"#),
            (r#"{"pin": 1234, "step": "ready"}"#, r#"{"pin": <removed>, "step": "ready"}"#),
            ("tool --ssid Home --ok -psk a --port 22", "tool --ssid <removed> --ok -psk <removed> --port 22"),
            ("mac_addr=12 34 56 ab cd ef state=up", "mac_addr=<removed> state=up"),
            ("mac_addr=12 34 56 ab cd ef, state=up", "mac_addr=<removed>, state=up"),
            ("phone: alice state=2", "phone: <removed> state=2"),
            ("tool --passphrase 'my -secret' --ok", "tool --passphrase <removed> --ok"),
            ("tool --passphrase \"my --secret\" --port 22 --kind 'usb'", "tool --passphrase <removed> --port 22 --kind 'usb'"),
            (
                "[Wireless] Wi-Fi Direct AP: passphrase from /x/wfd: 'home1234' (decoded, 8 chars",
                "[Wireless] Wi-Fi Direct AP: passphrase from /x/wfd: '<removed>' (decoded, 8 chars",
            ),
            (r"\x1b]0;Bobs phone\x07step: \x1b]0;x\x1b\\ready", "step: ready"),
        ] {
            assert_eq!(clean(line), expected);
        }
    }

    /// Somebody can have these names, so they must not count as ordinary words.
    #[test]
    fn no_name_is_an_ordinary_word() {
        for name in "
            alice bob max mark will may art grace hope rich bill frank hunter chase jack victor drew ray rob pat sue dawn
            carter page cash hans anna jan lars uwe udo kai tim tom ben leon paul peter karl emma mia lena nina eva ali
            can cem deniz ece eda ada elif emre eren kaya aslan su nur sel mine melek alp son ilk ay ahmet mehmet ayşe
            fatma mustafa zeynep hakan oğuz koray smith miller weber jones demir çelik yıldız öztürk king young
            street st road rd lane avenue park weg allee platz strasse straße gasse sokak cadde mahalle baker linden bonn
            london munich berlin ankara izmir istanbul"
            .split_whitespace()
        {
            assert!(!ORDINARY.contains(name), "{name}");
            assert!(!says_nothing(name) && !says_nothing(&format!("iPhone {name}")), "{name}");
        }
        assert!(ORDINARY.iter().all(|word| word.bytes().all(|b| b.is_ascii_lowercase())));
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
        let slash = Redactor::for_user(Some("/Users/zoe/".into()));
        assert_eq!(slash.clean("zoe saved /Users/zoe/a.log"), "<user> saved ~/a.log");
        assert_eq!(Redactor::for_user(Some("/".into())).clean("a/b //"), "a/b //");
        // The account of the head unit is in every log and says nothing.
        assert_eq!(Redactor::for_user(Some("/home/root".into())).clean("as root"), "as root");
    }

    #[test]
    fn a_name_seen_once_goes_from_every_text() {
        let mut redactor = Redactor::for_user(None);
        redactor.learn("airplay: iPhone \"Kermit\" (iPhone17,3)\nssid='Froschteich' ch=6\nname=\"iPhone\"\nname='/x/y'");
        let cleaned = redactor.clean("x Kermit y Froschteich iPhone /x/y Kermits");
        assert_eq!(cleaned, "x <name> y <name> iPhone /x/y Kermits");
        redactor.learn("phone 'Gonzo=1' joined\nname=\"state=ready\"");
        assert_eq!(redactor.clean("Gonzo=1 left, state=ready"), "<name> left, state=ready");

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

    /// Programs, networks and states can stand where a name is expected.
    #[test]
    fn ordinary_words_are_not_learned() {
        let mut redactor = Redactor::for_user(None);
        let words = "failed disconnected unplugged down carplayd native_service eth0 wlan0 btmgrd";
        for word in words.split(' ') {
            for line in ["device \"{}\" x", "name='{}'", "\"name\": \"{}\""] {
                redactor.learn(&line.replace("{}", word));
            }
            if word != "btmgrd" {
                for line in ["phone '{}'", "ssid={} ch=6", "ssid: {}", "wifi \"{}\"", "caller: {}", "device_name=\"{}\"", "access point \"{}\""] {
                    redactor.learn(&line.replace("{}", word));
                }
            }
        }
        redactor.learn("phone 'not connected' ssid=\"no network\"");
        for text in [words, "Failed: the iPhone was unplugged, not connected, no network", "carplayd: eth0 down"] {
            assert_eq!(redactor.clean(text), text);
        }
        // The first of two values in one line, small letters behind a clear name, and the Turkish letters for I.
        redactor.learn("ssid: teichnetz, up\nssid=froschnetz ch=6\ndevice_name: Işıl Phone, ok");
        assert_eq!(redactor.clean("TEICHNETZ Froschnetz ışıl phone IŞIL PHONE"), "<name> <name> <name> <name>");
    }

    /// The longest name counts, but only where it stands alone.
    #[test]
    fn names_that_begin_alike_are_all_found() {
        let mut redactor = Redactor::for_user(None);
        redactor.learn("phone 'Bob'\nphone 'Bob S'\nphone 'Bob Smi'\nphone 'Bobby'");
        assert_eq!(redactor.clean("Bob, Bob S, Bob Smi, Bob Smith, Bobby, Bobbys"), "<name>, <name>, <name>, <name> Smith, <name>, Bobbys");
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

    fn time_for(text: &str) -> std::time::Duration {
        let start = std::time::Instant::now();
        let mut redactor = Redactor::for_user(None);
        redactor.learn(text);
        redactor.clean(text);
        start.elapsed()
    }

    /// The longest lines that count. A time that grows faster than the line shows here: with the square of the
    /// length, some of them took 10 seconds and more.
    #[test]
    fn the_time_does_not_grow_faster_than_a_line() {
        for part in [
            "key: ", "address: ", "phone: ", "key=", "phone=\"", "phone:[", "phone:{\"", "address=\"\\\" ", "a) :", "serial", "fahrgestell",
            "12_", "a-", "iPhone--", "a-iPhone ", "car's phone ", "Bob's phone ", "'1' ", "--ssid ", "rootkey+1", "a:b:c:d ", "\\e]0;",
            "0123456789abcdef0123456789abcdef ", "--psk 'a' ", "--psk 'a", "password 'a' ", "psk ", "`usb` ",
        ] {
            let time = time_for(&part.repeat(MAX_LINE_BYTES / part.len()));
            assert!(time < std::time::Duration::from_secs(8), "{part:?}: {time:?}");
        }
        // Dumps that begin in the middle of a word and are too short without their first byte: one second for a line,
        // where others take 30 ms.
        for part in ["z00,00,00,00,00,00,00,00;", "z00 00 00 00 00 00 00 00 "] {
            let time = time_for(&(part.repeat(MAX_LINE_BYTES / part.len()) + "\n").repeat(10));
            assert!(time < std::time::Duration::from_secs(5), "{part:?}: {time:?}");
        }
        let quotes = format!("ssid=\"{}", "\\\" ".repeat(30_000));
        assert!(time_for(&quotes) < std::time::Duration::from_secs(8));
        assert!(time_for(&quotes[..MAX_LINE_BYTES]) < std::time::Duration::from_secs(8));
    }

    /// Several MB with thousands of names. More than `MAX_NAMES` are not learned, and still go where the line says
    /// what they are.
    #[test]
    fn a_large_log_with_many_names_takes_no_long_time() {
        let mut log = String::new();
        for n in 0.. {
            log.push_str(&format!("[2026-12-29T12:34:56Z] [INFO] [nbt] usb: pipe 85: a transfer ended, {n} bytes moved\n"));
            log.push_str(&format!("wifi: access point \"Teich {n} net\" up\nssid=Frosch{n}netz ch=6\n"));
            log.push_str("Teich 1 net, FROSCH2NETZ and a line without a name\n");
            if log.len() > 3 << 20 {
                break;
            }
        }
        let start = std::time::Instant::now();
        let mut redactor = Redactor::for_user(None);
        redactor.learn(&log);
        redactor.learn(&log);
        assert_eq!(redactor.names.count, MAX_NAMES);
        let cleaned = redactor.clean(&log);
        let time = start.elapsed();
        assert!(!cleaned.contains("Teich") && !cleaned.to_lowercase().contains("frosch"));
        assert!(cleaned.contains("a transfer ended, 5 bytes moved") && cleaned.contains("ssid=<removed> ch=6"));
        assert!(time < std::time::Duration::from_secs(90), "{time:?}");
    }
}
