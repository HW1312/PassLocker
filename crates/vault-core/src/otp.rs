use hmac::{Hmac, KeyInit, Mac};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Sha256, Sha512};
use zeroize::Zeroizing;

use crate::{Error, Result, Secret};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Algorithm {
    #[default]
    Sha1,
    Sha256,
    Sha512,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtpConfig {
    secret: Secret,
    #[serde(default)]
    pub algorithm: Algorithm,
    pub digits: u8,
    pub period: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtpAccount {
    pub issuer: String,
    pub account: String,
    pub config: OtpConfig,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtpImport {
    pub accounts: Vec<OtpAccount>,
    pub unsupported: usize,
    pub part: Option<(u32, u32)>,
}

impl OtpConfig {
    pub fn from_base32(secret: &str) -> Result<Self> {
        Self::new(secret, Algorithm::Sha1, 6, 30)
    }

    pub fn new(secret: &str, algorithm: Algorithm, digits: u8, period: u32) -> Result<Self> {
        let mut cleaned = Zeroizing::new(String::with_capacity(secret.len()));
        cleaned.extend(
            secret
                .chars()
                .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '='))
                .map(|c| c.to_ascii_uppercase()),
        );
        let raw = decode_base32(&cleaned)?;
        if raw.is_empty() {
            return Err(Error::Otp("The OTP secret is empty."));
        }
        if !(6..=8).contains(&digits) {
            return Err(Error::Otp("OTP codes must have 6 to 8 digits."));
        }
        if !(1..=3600).contains(&period) {
            return Err(Error::Otp("The OTP interval is invalid."));
        }
        Ok(Self {
            secret: Secret::new(cleaned.as_str()),
            algorithm,
            digits,
            period,
        })
    }

    pub fn code_at(&self, unix_seconds: u64) -> Result<Secret> {
        let key = decode_base32(self.secret.expose())?;
        if !(6..=8).contains(&self.digits) || self.period == 0 {
            return Err(Error::Otp("The OTP settings are invalid."));
        }
        let counter = (unix_seconds / u64::from(self.period)).to_be_bytes();
        let digest = match self.algorithm {
            Algorithm::Sha1 => hmac::<Hmac<Sha1>>(&key, &counter)?,
            Algorithm::Sha256 => hmac::<Hmac<Sha256>>(&key, &counter)?,
            Algorithm::Sha512 => hmac::<Hmac<Sha512>>(&key, &counter)?,
        };
        let offset = usize::from(digest[digest.len() - 1] & 0x0f);
        let word: [u8; 4] = std::array::from_fn(|i| digest[offset + i]);
        let value = (u32::from_be_bytes(word) & 0x7fff_ffff) % 10u32.pow(u32::from(self.digits));
        Ok(Secret::new(format!(
            "{value:0width$}",
            width = usize::from(self.digits)
        )))
    }

    pub fn seconds_left(&self, unix_seconds: u64) -> u64 {
        let period = u64::from(self.period.max(1));
        period - unix_seconds % period
    }
}

fn hmac<M: Mac + KeyInit>(key: &[u8], message: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let mut mac = <M as KeyInit>::new_from_slice(key)
        .map_err(|_| Error::Otp("The OTP secret is invalid."))?;
    mac.update(message);
    Ok(Zeroizing::new(mac.finalize().into_bytes().to_vec()))
}

fn decode_base32(text: &str) -> Result<Zeroizing<Vec<u8>>> {
    let mut spec = data_encoding::BASE32_NOPAD.specification();
    spec.check_trailing_bits = false;
    spec.encoding()
        .map_err(|_| Error::Otp("Base32 is not available."))?
        .decode(text.as_bytes())
        .map(Zeroizing::new)
        .map_err(|_| Error::Otp("The OTP secret is not valid Base32 (A–Z, 2–7)."))
}

pub fn parse(input: &str) -> Result<OtpImport> {
    let input = input.trim();
    let lower = input
        .get(..20.min(input.len()))
        .unwrap_or(input)
        .to_ascii_lowercase();
    if lower.starts_with("otpauth-migration:") {
        parse_migration(input)
    } else if lower.starts_with("otpauth:") {
        Ok(OtpImport {
            accounts: vec![parse_otpauth(input)?],
            unsupported: 0,
            part: None,
        })
    } else {
        let account = OtpAccount {
            issuer: String::new(),
            account: String::new(),
            config: OtpConfig::from_base32(input)?,
        };
        Ok(OtpImport {
            accounts: vec![account],
            unsupported: 0,
            part: None,
        })
    }
}

pub fn parse_qr_image(bytes: &[u8]) -> Result<Vec<OtpImport>> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    reader.limits(limits);
    let picture = reader
        .decode()
        .map_err(|_| Error::Otp("The image cannot be opened."))?
        .to_luma8();
    let mut prepared = rqrr::PreparedImage::prepare(picture);
    let contents: Vec<Zeroizing<String>> = prepared
        .detect_grids()
        .iter()
        .filter_map(|grid| grid.decode().ok())
        .map(|(_, text)| Zeroizing::new(text))
        .collect();
    if contents.is_empty() {
        return Err(Error::Otp("There is no readable QR code in the image."));
    }
    let imports: Vec<_> = contents
        .iter()
        .filter(|text| text.to_ascii_lowercase().starts_with("otpauth"))
        .map(|text| parse(text))
        .collect::<Result<_>>()?;
    if imports.is_empty() {
        return Err(Error::Otp("The QR code does not contain an OTP account."));
    }
    Ok(imports)
}

fn decode_component(text: &str) -> String {
    percent_decode_str(text)
        .decode_utf8_lossy()
        .trim()
        .to_owned()
}

fn query_pairs(uri: &str) -> impl Iterator<Item = (String, Zeroizing<String>)> + '_ {
    let query = uri.split_once('?').map_or("", |(_, query)| query);
    let query = query.split_once('#').map_or(query, |(query, _)| query);
    query.split('&').filter_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        Some((
            name.to_ascii_lowercase(),
            Zeroizing::new(decode_component(value)),
        ))
    })
}

fn parse_otpauth(uri: &str) -> Result<OtpAccount> {
    let rest = uri.split_once("://").map_or("", |(_, rest)| rest);
    let path = rest.split(['?', '#']).next().unwrap_or("");
    let (kind, label) = path.split_once('/').unwrap_or((path, ""));
    if kind.eq_ignore_ascii_case("hotp") {
        return Err(Error::Otp("Counter-based codes (HOTP) are not supported."));
    }
    if !kind.eq_ignore_ascii_case("totp") {
        return Err(Error::Otp("Unknown kind of OTP link."));
    }

    let label = decode_component(label);
    let (mut issuer, account) = match label.split_once(':') {
        Some((issuer, account)) => (issuer.trim().to_owned(), account.trim().to_owned()),
        None => (String::new(), label),
    };
    let (mut secret, mut algorithm, mut digits, mut period) = (None, Algorithm::Sha1, 6, 30);
    for (name, value) in query_pairs(uri) {
        match name.as_str() {
            "secret" => secret = Some(value),
            "issuer" if !value.is_empty() => issuer = value.to_string(),
            "algorithm" => {
                algorithm = match value.to_ascii_uppercase().replace('-', "").as_str() {
                    "SHA1" => Algorithm::Sha1,
                    "SHA256" => Algorithm::Sha256,
                    "SHA512" => Algorithm::Sha512,
                    _ => return Err(Error::Otp("Unknown OTP algorithm.")),
                }
            }
            "digits" => {
                digits = value
                    .parse()
                    .map_err(|_| Error::Otp("Invalid number of digits in the OTP link."))?
            }
            "period" => {
                period = value
                    .parse()
                    .map_err(|_| Error::Otp("Invalid interval in the OTP link."))?
            }
            _ => {}
        }
    }
    let secret = secret.ok_or(Error::Otp("The OTP link does not contain a secret."))?;
    Ok(OtpAccount {
        issuer,
        account,
        config: OtpConfig::new(&secret, algorithm, digits, period)?,
    })
}

const BROKEN_EXPORT: Error = Error::Otp("The export from Google Authenticator is damaged.");

fn parse_migration(uri: &str) -> Result<OtpImport> {
    let data = query_pairs(uri)
        .find(|(name, _)| name == "data")
        .map(|(_, value)| value)
        .ok_or(BROKEN_EXPORT)?;
    let data = Zeroizing::new(data.replace(' ', "+"));
    let raw = data_encoding::BASE64_NOPAD
        .decode(data.trim_end_matches('=').as_bytes())
        .map(Zeroizing::new)
        .map_err(|_| BROKEN_EXPORT)?;

    let mut import = OtpImport {
        accounts: Vec::new(),
        unsupported: 0,
        part: None,
    };
    let (mut batch_size, mut batch_index) = (1, 0);
    let mut fields = Protobuf(&raw);
    while let Some((number, value)) = fields.next()? {
        match (number, value) {
            (1, Field::Bytes(bytes)) => match parse_migration_account(bytes)? {
                Some(account) => import.accounts.push(account),
                None => import.unsupported += 1,
            },
            (3, Field::Varint(value)) => batch_size = value,
            (4, Field::Varint(value)) => batch_index = value,
            _ => {}
        }
    }
    if batch_size > 1 {
        let as_u32 = |value: u64| u32::try_from(value).map_err(|_| BROKEN_EXPORT);
        import.part = Some((as_u32(batch_index)?.saturating_add(1), as_u32(batch_size)?));
    }
    Ok(import)
}

fn parse_migration_account(bytes: &[u8]) -> Result<Option<OtpAccount>> {
    let mut secret: &[u8] = &[];
    let (mut name, mut issuer) = (String::new(), String::new());
    let (mut algorithm, mut digits, mut kind) = (0, 0, 0);
    let mut fields = Protobuf(bytes);
    while let Some((number, value)) = fields.next()? {
        match (number, value) {
            (1, Field::Bytes(value)) => secret = value,
            (2, Field::Bytes(value)) => name = String::from_utf8_lossy(value).trim().to_owned(),
            (3, Field::Bytes(value)) => issuer = String::from_utf8_lossy(value).trim().to_owned(),
            (4, Field::Varint(value)) => algorithm = value,
            (5, Field::Varint(value)) => digits = value,
            (6, Field::Varint(value)) => kind = value,
            _ => {}
        }
    }
    let algorithm = match algorithm {
        0 | 1 => Algorithm::Sha1,
        2 => Algorithm::Sha256,
        3 => Algorithm::Sha512,
        _ => return Ok(None),
    };
    if !matches!(kind, 0 | 2) {
        return Ok(None);
    }
    let digits = if digits == 2 { 8 } else { 6 };
    let account = match name.split_once(':') {
        Some((prefix, account)) if issuer.is_empty() || prefix.trim() == issuer => {
            issuer = prefix.trim().to_owned();
            account.trim().to_owned()
        }
        _ => name,
    };
    let secret = Zeroizing::new(data_encoding::BASE32_NOPAD.encode(secret));
    let config = OtpConfig::new(&secret, algorithm, digits, 30)?;
    Ok(Some(OtpAccount {
        issuer,
        account,
        config,
    }))
}

enum Field<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Skipped,
}

struct Protobuf<'a>(&'a [u8]);

impl<'a> Protobuf<'a> {
    fn next(&mut self) -> Result<Option<(u64, Field<'a>)>> {
        if self.0.is_empty() {
            return Ok(None);
        }
        let tag = self.varint()?;
        let field = match tag & 7 {
            0 => Field::Varint(self.varint()?),
            1 => {
                self.bytes(8)?;
                Field::Skipped
            }
            2 => {
                let len = usize::try_from(self.varint()?).map_err(|_| BROKEN_EXPORT)?;
                Field::Bytes(self.bytes(len)?)
            }
            5 => {
                self.bytes(4)?;
                Field::Skipped
            }
            _ => return Err(BROKEN_EXPORT),
        };
        Ok(Some((tag >> 3, field)))
    }

    fn varint(&mut self) -> Result<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = self.bytes(1)?[0];
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(BROKEN_EXPORT)
    }

    fn bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(len).ok_or(BROKEN_EXPORT)?;
        self.0 = rest;
        Ok(head)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_rfc_6238_vectors() {
        let secret = |len: usize| {
            let ascii: Vec<u8> = b"1234567890".iter().copied().cycle().take(len).collect();
            data_encoding::BASE32_NOPAD.encode(&ascii)
        };
        let sha1 = OtpConfig::new(&secret(20), Algorithm::Sha1, 8, 30).unwrap();
        let sha256 = OtpConfig::new(&secret(32), Algorithm::Sha256, 8, 30).unwrap();
        let sha512 = OtpConfig::new(&secret(64), Algorithm::Sha512, 8, 30).unwrap();
        for (time, expected) in [
            (59, ["94287082", "46119246", "90693936"]),
            (1_111_111_109, ["07081804", "68084774", "25091201"]),
            (1_111_111_111, ["14050471", "67062674", "99943326"]),
            (1_234_567_890, ["89005924", "91819424", "93441116"]),
            (2_000_000_000, ["69279037", "90698825", "38618901"]),
            (20_000_000_000, ["65353130", "77737706", "47863826"]),
        ] {
            let actual = [&sha1, &sha256, &sha512].map(|config| config.code_at(time).unwrap());
            assert_eq!(actual.each_ref().map(Secret::expose), expected, "T={time}");
        }
    }

    #[test]
    fn countdown_covers_the_full_period() {
        let config = OtpConfig::from_base32("JBSWY3DPEHPK3PXP").unwrap();
        assert_eq!(
            [0, 1, 29, 30].map(|t| config.seconds_left(t)),
            [30, 29, 1, 30]
        );
    }

    #[test]
    fn typed_secrets_may_contain_spaces_and_lowercase() {
        let typed = OtpConfig::from_base32("jbsw y3dp-ehpk 3pxp==").unwrap();
        assert_eq!(typed, OtpConfig::from_base32("JBSWY3DPEHPK3PXP").unwrap());
        assert!(OtpConfig::from_base32("not base32!").is_err());
        assert!(OtpConfig::from_base32("  ").is_err());
    }

    #[test]
    fn reads_otpauth_links() {
        let import = parse(
            "otpauth://totp/ACME%20Co:john@example.com?secret=JBSWY3DPEHPK3PXP&issuer=ACME%20Co&algorithm=SHA256&digits=8&period=60",
        )
        .unwrap();
        let account = &import.accounts[0];
        assert_eq!(
            (account.issuer.as_str(), account.account.as_str()),
            ("ACME Co", "john@example.com")
        );
        assert_eq!(
            (
                account.config.algorithm,
                account.config.digits,
                account.config.period
            ),
            (Algorithm::Sha256, 8, 60)
        );
        for bad in [
            "otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP&counter=1",
            "otpauth://totp/x",
            "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&digits=99",
            "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&period=0",
            "otpauth://",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    fn field(number: u8, bytes: &[u8]) -> Vec<u8> {
        [
            &[number << 3 | 2, u8::try_from(bytes.len()).unwrap()],
            bytes,
        ]
        .concat()
    }

    fn migration_uri() -> String {
        let totp = [
            field(1, b"Hello!\xde\xad\xbe\xef"),
            field(2, b"ACME:john@example.com"),
            field(3, b"ACME"),
            vec![4 << 3, 1, 5 << 3, 1, 6 << 3, 2],
        ]
        .concat();
        let hotp = [field(1, b"secret"), vec![6 << 3, 1]].concat();
        let payload = [
            field(1, &totp),
            field(1, &hotp),
            vec![2 << 3, 1, 3 << 3, 2, 4 << 3, 0],
        ]
        .concat();
        let data = data_encoding::BASE64.encode(&payload);
        format!(
            "otpauth-migration://offline?data={}",
            percent_encoding::utf8_percent_encode(&data, percent_encoding::NON_ALPHANUMERIC)
        )
    }

    #[test]
    fn reads_google_authenticator_exports() {
        let import = parse(&migration_uri()).unwrap();
        assert_eq!(
            (import.accounts.len(), import.unsupported, import.part),
            (1, 1, Some((1, 2)))
        );
        let account = &import.accounts[0];
        assert_eq!(
            (account.issuer.as_str(), account.account.as_str()),
            ("ACME", "john@example.com")
        );
        assert_eq!(
            account.config,
            OtpConfig::from_base32("JBSWY3DPEHPK3PXP").unwrap()
        );
    }

    #[test]
    fn truncated_exports_fail_cleanly() {
        for data in ["", "CgA", "Cv8", "CgUKAw", "////////////////"] {
            if let Ok(import) = parse(&format!("otpauth-migration://offline?data={data}")) {
                assert!(import.accounts.is_empty(), "{data}");
            }
        }
    }

    #[test]
    fn reads_qr_codes_from_images() {
        let picture = |text: &str| {
            let code = qrcode::QrCode::new(text).unwrap();
            let picture = code
                .render::<image::Luma<u8>>()
                .min_dimensions(400, 400)
                .build();
            let mut png = std::io::Cursor::new(Vec::new());
            picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
            png.into_inner()
        };
        let uri = migration_uri();
        assert_eq!(
            parse_qr_image(&picture(&uri)).unwrap(),
            vec![parse(&uri).unwrap()]
        );
        assert!(parse_qr_image(&picture("https://example.com")).is_err());
        assert!(parse_qr_image(b"not an image").is_err());
    }
}
