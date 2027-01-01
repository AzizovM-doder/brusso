//! Encodings, hashes, random strings and dates shared by the signing schemes.

use base64::Engine as _;
use hmac::{Mac, SimpleHmac};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use rand::Rng as _;
use sha2::Digest;
use std::time::{SystemTime, UNIX_EPOCH};

/// RFC 3986 unreserved characters stay as they are.
const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

pub(crate) fn encode(text: &str) -> String {
    utf8_percent_encode(text, UNRESERVED).to_string()
}

pub(crate) fn decode(text: &str) -> String {
    percent_encoding::percent_decode_str(text)
        .decode_utf8_lossy()
        .into_owned()
}

/// The query as percent-decoded pairs. `+` is kept as written.
pub(crate) fn query_pairs(url: &url::Url) -> Vec<(String, String)> {
    url.query()
        .unwrap_or_default()
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(name), decode(value))
        })
        .collect()
}

pub(crate) fn base64(bytes: impl AsRef<[u8]>) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub(crate) fn base64_url(bytes: impl AsRef<[u8]>) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub(crate) fn unbase64(text: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD
        .decode(text.trim())
        .ok()
}

pub(crate) fn hex(bytes: impl AsRef<[u8]>) -> String {
    bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn hash<D: Digest>(data: impl AsRef<[u8]>) -> Vec<u8> {
    D::digest(data.as_ref()).to_vec()
}

pub(crate) fn hmac<D>(key: impl AsRef<[u8]>, data: impl AsRef<[u8]>) -> Vec<u8>
where
    D: Digest + sha2::digest::core_api::BlockSizeUser,
{
    let mut mac =
        <SimpleHmac<D> as Mac>::new_from_slice(key.as_ref()).expect("HMAC takes any key length");
    mac.update(data.as_ref());
    mac.finalize().into_bytes().to_vec()
}

pub(crate) fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    rand::thread_rng().fill(&mut bytes[..]);
    bytes
}

/// A date and time in UTC.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Utc {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub millis: u32,
}

impl Utc {
    pub fn now() -> Self {
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Self::from_unix(since.as_secs(), since.subsec_millis())
    }

    /// Howard Hinnant's `civil_from_days`.
    pub fn from_unix(seconds: u64, millis: u32) -> Self {
        let days = (seconds / 86_400) as i64 + 719_468;
        let era = days.div_euclid(146_097);
        let doe = days.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let year = yoe + era * 400 + i64::from(month <= 2);
        let rest = (seconds % 86_400) as u32;
        Utc {
            year,
            month,
            day,
            hour: rest / 3600,
            minute: rest / 60 % 60,
            second: rest % 60,
            millis,
        }
    }

    /// `2024-01-31T10:20:30.123Z`
    pub fn iso(&self) -> String {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
            self.year, self.month, self.day, self.hour, self.minute, self.second, self.millis
        )
    }

    /// `20240131T102030Z`, the form AWS signs.
    pub fn compact(&self) -> String {
        format!(
            "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

pub(crate) fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// A random version 4 UUID.
pub(crate) fn uuid() -> String {
    let mut b = random_bytes::<16>();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = hex(b);
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

/// The `{{$name}}` variables Brusso generates, with the names Bruno and Postman
/// use for them.
pub const DYNAMIC_VARIABLES: &[&str] = &[
    "$guid",
    "$randomUUID",
    "$timestamp",
    "$isoTimestamp",
    "$randomInt",
    "$randomBoolean",
    "$randomAlphaNumeric",
    "$randomNanoId",
    "$randomEmail",
    "$randomFirstName",
    "$randomLastName",
    "$randomFullName",
    "$randomUserName",
    "$randomPassword",
    "$randomPhoneNumber",
    "$randomCity",
    "$randomCountry",
    "$randomStreetAddress",
    "$randomCompanyName",
    "$randomWord",
    "$randomWords",
    "$randomLoremSentence",
    "$randomUrl",
    "$randomDomainName",
    "$randomIP",
    "$randomIPV6",
    "$randomColor",
    "$randomHexColor",
    "$randomPrice",
];

const FIRST_NAMES: [&str; 12] = [
    "Ali", "Amina", "Daniel", "Elena", "Farrukh", "Grace", "Hugo", "Iris", "Jamshed", "Lola",
    "Maya", "Noah",
];
const LAST_NAMES: [&str; 12] = [
    "Ahmadov", "Brown", "Costa", "Davis", "Karimov", "Lee", "Meyer", "Novak", "Okafor", "Rahimova",
    "Silva", "Tanaka",
];
const CITIES: [&str; 10] = [
    "Dushanbe", "London", "Tokyo", "Berlin", "Nairobi", "Lima", "Toronto", "Madrid", "Seoul",
    "Cairo",
];
const COUNTRIES: [&str; 10] = [
    "Tajikistan",
    "France",
    "Japan",
    "Brazil",
    "Kenya",
    "Canada",
    "Spain",
    "India",
    "Egypt",
    "Norway",
];
const WORDS: [&str; 16] = [
    "alpha", "bridge", "cedar", "delta", "ember", "forest", "granite", "harbor", "island",
    "juniper", "lantern", "meadow", "orbit", "prairie", "river", "summit",
];
const COLORS: [&str; 10] = [
    "red", "orange", "yellow", "green", "teal", "blue", "purple", "pink", "black", "white",
];

/// The value of `{{$name}}`. `None` if the name is not one of them.
pub(crate) fn dynamic_variable(name: &str) -> Option<String> {
    let mut rng = rand::thread_rng();
    let mut pick = |list: &[&str]| list[rng.gen_range(0..list.len())].to_string();
    let value = match name {
        "$randomFirstName" => pick(&FIRST_NAMES),
        "$randomLastName" => pick(&LAST_NAMES),
        "$randomFullName" => format!("{} {}", pick(&FIRST_NAMES), pick(&LAST_NAMES)),
        "$randomCity" => pick(&CITIES),
        "$randomCountry" => pick(&COUNTRIES),
        "$randomWord" => pick(&WORDS),
        "$randomWords" => format!("{} {} {}", pick(&WORDS), pick(&WORDS), pick(&WORDS)),
        "$randomLoremSentence" => {
            let mut sentence: Vec<String> = (0..6).map(|_| pick(&WORDS)).collect();
            sentence[0][..1].make_ascii_uppercase();
            format!("{}.", sentence.join(" "))
        }
        "$randomColor" => pick(&COLORS),
        "$randomCompanyName" => format!("{} {}", pick(&LAST_NAMES), pick(&["LLC", "Inc", "Group"])),
        "$randomDomainName" => format!("{}.example", pick(&WORDS)),
        "$randomUrl" => format!("https://{}.example", pick(&WORDS)),
        "$randomUserName" => format!(
            "{}_{}",
            pick(&FIRST_NAMES).to_lowercase(),
            rand::thread_rng().gen_range(10..1000)
        ),
        "$randomStreetAddress" => {
            let street = pick(&WORDS);
            format!("{} {street} street", rand::thread_rng().gen_range(1..300))
        }
        other => return other_variable(other),
    };
    Some(value)
}

fn other_variable(name: &str) -> Option<String> {
    let mut rng = rand::thread_rng();
    let alphanumeric = |rng: &mut rand::rngs::ThreadRng, length: usize| -> String {
        (0..length)
            .map(|_| char::from(rng.sample(rand::distributions::Alphanumeric)))
            .collect()
    };
    Some(match name {
        "$guid" | "$randomUUID" => uuid(),
        "$timestamp" => unix_seconds().to_string(),
        "$isoTimestamp" => Utc::now().iso(),
        "$randomInt" => rng.gen_range(0..1000).to_string(),
        "$randomBoolean" => rng.gen_bool(0.5).to_string(),
        "$randomAlphaNumeric" => alphanumeric(&mut rng, 1),
        "$randomNanoId" => alphanumeric(&mut rng, 21),
        "$randomPassword" => alphanumeric(&mut rng, 16),
        "$randomEmail" => format!(
            "user{}@example.{}",
            rng.gen_range(1000..100_000),
            ["com", "org", "net"][rng.gen_range(0..3)]
        ),
        "$randomPhoneNumber" => format!(
            "+1-555-{:03}-{:04}",
            rng.gen_range(0..1000),
            rng.gen_range(0..10_000)
        ),
        "$randomIP" => format!(
            "{}.{}.{}.{}",
            rng.gen_range(1..224),
            rng.gen_range(0..256),
            rng.gen_range(0..256),
            rng.gen_range(1..255)
        ),
        "$randomIPV6" => (0..8)
            .map(|_| format!("{:x}", rng.gen_range(0..=0xffff_u32)))
            .collect::<Vec<_>>()
            .join(":"),
        "$randomHexColor" => format!("#{:06x}", rng.gen_range(0..=0xff_ffff_u32)),
        "$randomPrice" => format!("{}.{:02}", rng.gen_range(1..1000), rng.gen_range(0..100)),
        _ => return None,
    })
}

/// An RSA SHA-256 signature (`RS256`) with a PEM private key, or nothing when
/// the key cannot be read or used.
pub fn rs256(pem: &str, data: &[u8]) -> Option<Vec<u8>> {
    use rsa::pkcs1::DecodeRsaPrivateKey as _;
    use rsa::pkcs8::DecodePrivateKey as _;

    let pem = pem.trim();
    let key = rsa::RsaPrivateKey::from_pkcs8_pem(pem)
        .ok()
        .or_else(|| rsa::RsaPrivateKey::from_pkcs1_pem(pem).ok())?;
    key.sign_with_rng(
        &mut rand::thread_rng(),
        rsa::Pkcs1v15Sign::new::<sha2::Sha256>(),
        &sha2::Sha256::digest(data),
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_dynamic_variable_has_a_value() {
        for name in DYNAMIC_VARIABLES {
            let value = dynamic_variable(name);
            assert!(value.is_some_and(|v| !v.is_empty()), "{name}");
        }
        assert_eq!(dynamic_variable("$nope"), None);
    }

    #[test]
    fn dates_and_hashes() {
        assert_eq!(
            Utc::from_unix(1_440_938_160, 5).iso(),
            "2015-08-30T12:36:00.005Z"
        );
        assert_eq!(Utc::from_unix(951_782_400, 0).compact(), "20000229T000000Z");
        assert_eq!(
            hex(hmac::<sha2::Sha256>(
                "key",
                "The quick brown fox jumps over the lazy dog"
            )),
            "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
        );
    }
}
