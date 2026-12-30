//! NTLMv2 (MS-NLMP). It authenticates a connection, so both messages have to
//! travel over the same one.

use md4::Md4;
use md5::Md5;

use crate::util::{hash, hmac, random_bytes, unix_seconds};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ntlm {
    pub username: String,
    pub password: String,
    pub domain: String,
}

const SIGNATURE: &[u8] = b"NTLMSSP\0";
/// Unicode, OEM, request target, NTLM, always sign, extended session security.
const FLAGS: u32 = 0x0008_8207;

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

struct Challenge {
    server: [u8; 8],
    target_info: Vec<u8>,
}

fn read_u16(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn read_u32(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize)
}

fn parse_challenge(message: &[u8]) -> Option<Challenge> {
    if message.get(..8)? != SIGNATURE || read_u32(message, 8)? != 2 {
        return None;
    }
    let server = message.get(24..32)?.try_into().ok()?;
    let target_info = match (read_u16(message, 40), read_u32(message, 44)) {
        (Some(length), Some(offset)) => message.get(offset..offset.checked_add(length)?)?.to_vec(),
        _ => Vec::new(),
    };
    Some(Challenge {
        server,
        target_info,
    })
}

/// The server's clock, if the target information carries it (`MsvAvTimestamp`).
fn timestamp_of(mut info: &[u8]) -> Option<[u8; 8]> {
    while let (Some(id), Some(length)) = (read_u16(info, 0), read_u16(info, 2)) {
        if id == 7 {
            return info.get(4..12)?.try_into().ok();
        }
        if id == 0 {
            break;
        }
        info = info.get(4 + length..)?;
    }
    None
}

impl Ntlm {
    fn v2_hash(&self) -> Vec<u8> {
        let nt = hash::<Md4>(utf16(&self.password));
        let identity = format!("{}{}", self.username.to_uppercase(), self.domain);
        hmac::<Md5>(nt, utf16(&identity))
    }

    pub(crate) fn negotiate() -> Vec<u8> {
        let mut message = SIGNATURE.to_vec();
        message.extend(1u32.to_le_bytes());
        message.extend(FLAGS.to_le_bytes());
        // Empty domain and workstation fields.
        message.extend([0; 16]);
        message
    }

    /// The third message, answering the server's challenge.
    pub(crate) fn authenticate(&self, challenge: &[u8]) -> Option<Vec<u8>> {
        // 100 ns ticks since 1601.
        let now = (unix_seconds() + 11_644_473_600) * 10_000_000;
        self.authenticate_with(challenge, random_bytes(), now.to_le_bytes())
    }

    fn authenticate_with(
        &self,
        challenge: &[u8],
        client: [u8; 8],
        now: [u8; 8],
    ) -> Option<Vec<u8>> {
        let challenge = parse_challenge(challenge)?;
        let key = self.v2_hash();
        let server_time = timestamp_of(&challenge.target_info);

        let mut temp = vec![1, 1, 0, 0, 0, 0, 0, 0];
        temp.extend(server_time.unwrap_or(now));
        temp.extend(client);
        temp.extend([0; 4]);
        temp.extend(&challenge.target_info);
        temp.extend([0; 4]);

        let proof = hmac::<Md5>(&key, [&challenge.server[..], &temp].concat());
        let nt_response = [proof, temp].concat();
        let lm_response = if server_time.is_some() {
            vec![0; 24]
        } else {
            let mut response = hmac::<Md5>(&key, [challenge.server, client].concat());
            response.extend(client);
            response
        };

        let fields = [
            lm_response,
            nt_response,
            utf16(&self.domain),
            utf16(&self.username),
            Vec::new(),
            Vec::new(),
        ];
        let mut message = SIGNATURE.to_vec();
        message.extend(3u32.to_le_bytes());
        let mut offset = 64u32;
        for field in &fields {
            let length = u16::try_from(field.len()).ok()?;
            message.extend(length.to_le_bytes());
            message.extend(length.to_le_bytes());
            message.extend(offset.to_le_bytes());
            offset += u32::from(length);
        }
        message.extend(FLAGS.to_le_bytes());
        for field in fields {
            message.extend(field);
        }
        Some(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::hex;

    /// The worked example of MS-NLMP section 4.2.4.
    #[test]
    fn ms_nlmp_v2_example() {
        let ntlm = Ntlm {
            username: "User".into(),
            password: "Password".into(),
            domain: "Domain".into(),
        };
        assert_eq!(hex(ntlm.v2_hash()), "0c868a403bfd7a93a3001ef22ef02e3f");

        let mut info = Vec::new();
        for (id, name) in [(2u16, "Domain"), (1, "Server")] {
            info.extend(id.to_le_bytes());
            info.extend((utf16(name).len() as u16).to_le_bytes());
            info.extend(utf16(name));
        }
        info.extend([0; 4]);
        let mut challenge = SIGNATURE.to_vec();
        challenge.extend(2u32.to_le_bytes());
        challenge.extend([0; 12]);
        challenge.extend([0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef]);
        challenge.extend([0; 8]);
        challenge.extend((info.len() as u16).to_le_bytes());
        challenge.extend((info.len() as u16).to_le_bytes());
        challenge.extend(48u32.to_le_bytes());
        challenge.extend(&info);

        let message = ntlm
            .authenticate_with(&challenge, [0xaa; 8], [0; 8])
            .unwrap();
        let nt_offset = read_u32(&message, 24).unwrap();
        assert_eq!(
            hex(&message[nt_offset..nt_offset + 16]),
            "68cd0ab851e51c96aabc927bebef6a1c"
        );
    }
}
