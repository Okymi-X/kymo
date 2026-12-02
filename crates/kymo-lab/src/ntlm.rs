//! NTLMv2 client authentication, for WinRM. A login proves knowledge of the account's NT hash,
//! which is the MD4 of the UTF-16 password, so a password and a bare hash are equally good.
//! Only authentication is done: no signing and no sealing (the machine allows unencrypted
//! WinRM on the private lab network).
//!
//! Three messages cross: the client's Negotiate, the server's Challenge, and the client's
//! Authenticate, which holds the response.

use hmac::{Hmac, Mac};
use md4::{Digest, Md4};
use md5::Md5;

type HmacMd5 = Hmac<Md5>;

const SIGNATURE: &[u8; 8] = b"NTLMSSP\0";
const UNICODE: u32 = 0x0000_0001;
const REQUEST_TARGET: u32 = 0x0000_0004;
const NTLM: u32 = 0x0000_0200;
const EXTENDED_SESSION_SECURITY: u32 = 0x0008_0000;
const TARGET_INFO: u32 = 0x0080_0000;
const KEY_128: u32 = 0x2000_0000;
const KEY_56: u32 = 0x8000_0000;
const AV_TIMESTAMP: u16 = 7;

/// An NT hash: the MD4 of the password as UTF-16 little endian.
pub fn nt_hash(password: &str) -> [u8; 16] {
    let bytes: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
    Md4::digest(&bytes).into()
}

/// An NT hash written as 32 hex digits, or as `LM:NT` the way tools print it (the LM half is
/// ignored).
pub fn parse_nt_hash(text: &str) -> Option<[u8; 16]> {
    let text = text.trim();
    let nt = text.rsplit(':').next()?;
    if nt.len() != 32 || !nt.is_ascii() {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&nt[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

fn hmac_md5(key: &[u8], parts: &[&[u8]]) -> [u8; 16] {
    let mut mac = HmacMd5::new_from_slice(key).expect("HMAC takes a key of any length");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// The first message: the client says it speaks NTLM and asks for the server's challenge.
pub fn negotiate() -> Vec<u8> {
    let flags = UNICODE | REQUEST_TARGET | NTLM | EXTENDED_SESSION_SECURITY | KEY_128 | KEY_56;
    let mut out = Vec::with_capacity(32);
    out.extend_from_slice(SIGNATURE);
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    // Empty domain and workstation, both pointing just past the header.
    for _ in 0..2 {
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&32u32.to_le_bytes());
    }
    out
}

/// What the server's Challenge message holds.
pub struct Challenge {
    pub flags: u32,
    pub server_challenge: [u8; 8],
    pub target_info: Vec<u8>,
}

pub fn parse_challenge(message: &[u8]) -> Option<Challenge> {
    if message.len() < 48 || &message[..8] != SIGNATURE || message[8..12] != 2u32.to_le_bytes() {
        return None;
    }
    let flags = u32::from_le_bytes(message[20..24].try_into().ok()?);
    let server_challenge: [u8; 8] = message[24..32].try_into().ok()?;
    let len = usize::from(u16::from_le_bytes(message[40..42].try_into().ok()?));
    let at = u32::from_le_bytes(message[44..48].try_into().ok()?) as usize;
    let target_info = message.get(at..at.checked_add(len)?)?.to_vec();
    Some(Challenge {
        flags,
        server_challenge,
        target_info,
    })
}

/// The timestamp the server put in its target information, when it did.
fn server_timestamp(target_info: &[u8]) -> Option<[u8; 8]> {
    let mut rest = target_info;
    while rest.len() >= 4 {
        let id = u16::from_le_bytes([rest[0], rest[1]]);
        let len = usize::from(u16::from_le_bytes([rest[2], rest[3]]));
        let value = rest.get(4..4 + len)?;
        if id == AV_TIMESTAMP && len == 8 {
            return value.try_into().ok();
        }
        if id == 0 {
            return None;
        }
        rest = &rest[4 + len..];
    }
    None
}

/// The NTLMv2 proof and the blob it covers, for one challenge.
fn response(
    hash: &[u8; 16],
    user: &str,
    domain: &str,
    server_challenge: &[u8; 8],
    client_challenge: &[u8; 8],
    timestamp: &[u8; 8],
    target_info: &[u8],
) -> ([u8; 16], Vec<u8>) {
    let identity = utf16(&format!("{}{domain}", user.to_uppercase()));
    let key = hmac_md5(hash, &[&identity]);
    let mut blob = Vec::with_capacity(32 + target_info.len());
    blob.extend_from_slice(&[1, 1, 0, 0, 0, 0, 0, 0]);
    blob.extend_from_slice(timestamp);
    blob.extend_from_slice(client_challenge);
    blob.extend_from_slice(&[0; 4]);
    blob.extend_from_slice(target_info);
    blob.extend_from_slice(&[0; 4]);
    let proof = hmac_md5(&key, &[server_challenge, &blob]);
    (proof, blob)
}

/// Whether an Authenticate message answers `server_challenge` for the account with `hash`. The
/// lab host is only ever a client; this is for tests that stand in for a Windows machine.
pub fn verify(message: &[u8], hash: &[u8; 16], server_challenge: &[u8; 8]) -> bool {
    let field = |at: usize| -> Option<&[u8]> {
        let len = usize::from(u16::from_le_bytes(
            message.get(at..at + 2)?.try_into().ok()?,
        ));
        let offset = u32::from_le_bytes(message.get(at + 4..at + 8)?.try_into().ok()?) as usize;
        message.get(offset..offset.checked_add(len)?)
    };
    let (Some(nt), Some(domain), Some(user)) = (field(20), field(28), field(36)) else {
        return false;
    };
    if &message[..8] != SIGNATURE || nt.len() < 16 {
        return false;
    }
    let units = |b: &[u8]| -> String {
        let u: Vec<u16> = b
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16_lossy(&u)
    };
    let identity = utf16(&format!("{}{}", units(user).to_uppercase(), units(domain)));
    let key = hmac_md5(hash, &[&identity]);
    hmac_md5(&key, &[server_challenge, &nt[16..]])[..] == nt[..16]
}

/// The third message: the client's answer to the challenge.
pub fn authenticate(
    challenge: &Challenge,
    hash: &[u8; 16],
    user: &str,
    domain: &str,
    client_challenge: [u8; 8],
    now_filetime: u64,
) -> Vec<u8> {
    let timestamp =
        server_timestamp(&challenge.target_info).unwrap_or_else(|| now_filetime.to_le_bytes());
    let (proof, blob) = response(
        hash,
        user,
        domain,
        &challenge.server_challenge,
        &client_challenge,
        &timestamp,
        &challenge.target_info,
    );
    let mut nt_response = proof.to_vec();
    nt_response.extend_from_slice(&blob);
    let accepted = UNICODE
        | REQUEST_TARGET
        | NTLM
        | EXTENDED_SESSION_SECURITY
        | TARGET_INFO
        | KEY_128
        | KEY_56;
    let flags = challenge.flags & accepted;
    let parts: [Vec<u8>; 6] = [
        vec![0; 24],
        nt_response,
        utf16(domain),
        utf16(user),
        Vec::new(),
        Vec::new(),
    ];
    let mut out = Vec::new();
    out.extend_from_slice(SIGNATURE);
    out.extend_from_slice(&3u32.to_le_bytes());
    let mut offset = 64u32;
    for part in &parts {
        let len = u16::try_from(part.len()).unwrap_or(u16::MAX);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += u32::from(len);
    }
    out.extend_from_slice(&flags.to_le_bytes());
    out.resize(64, 0);
    for part in &parts {
        out.extend_from_slice(part);
    }
    out
}

/// Windows time (100 ns ticks since 1601) for the given Unix seconds.
pub fn filetime(unix_secs: u64) -> u64 {
    (unix_secs + 11_644_473_600) * 10_000_000
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn the_nt_hash_of_a_password_is_the_md4_of_its_utf16() {
        // The value MS-NLMP gives for "Password".
        assert_eq!(
            hex(&nt_hash("Password")),
            "a4f49c406510bdcab6824ee7c30fd852"
        );
    }

    #[test]
    fn a_hash_is_read_with_or_without_the_lm_half() {
        let plain = parse_nt_hash("a4f49c406510bdcab6824ee7c30fd852").unwrap();
        assert_eq!(hex(&plain), "a4f49c406510bdcab6824ee7c30fd852");
        let pair =
            parse_nt_hash("aad3b435b51404eeaad3b435b51404ee:a4f49c406510bdcab6824ee7c30fd852");
        assert_eq!(pair, Some(plain));
        assert!(parse_nt_hash("not a hash").is_none());
        assert!(parse_nt_hash("a4f49c406510bdcab6824ee7c30fd85").is_none());
    }

    #[test]
    fn the_ntlmv2_proof_matches_the_specification_example() {
        // MS-NLMP 4.2.4: user "User", domain "Domain", password "Password".
        let target_info = [
            0x02, 0x00, 0x0c, 0x00, 0x44, 0x00, 0x6f, 0x00, 0x6d, 0x00, 0x61, 0x00, 0x69, 0x00,
            0x6e, 0x00, 0x01, 0x00, 0x0c, 0x00, 0x53, 0x00, 0x65, 0x00, 0x72, 0x00, 0x76, 0x00,
            0x65, 0x00, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        let (proof, blob) = response(
            &nt_hash("Password"),
            "User",
            "Domain",
            &[0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef],
            &[0xaa; 8],
            &[0; 8],
            &target_info,
        );
        assert_eq!(hex(&proof), "68cd0ab851e51c96aabc927bebef6a1c");
        assert_eq!(&blob[..8], &[1, 1, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn the_messages_have_the_right_shape() {
        let n = negotiate();
        assert_eq!(&n[..8], SIGNATURE);
        assert_eq!(n.len(), 32);
        let mut challenge = vec![0u8; 56];
        challenge[..8].copy_from_slice(SIGNATURE);
        challenge[8..12].copy_from_slice(&2u32.to_le_bytes());
        challenge[20..24].copy_from_slice(&(UNICODE | NTLM | TARGET_INFO).to_le_bytes());
        challenge[24..32].copy_from_slice(&[7; 8]);
        challenge[40..42].copy_from_slice(&4u16.to_le_bytes());
        challenge[44..48].copy_from_slice(&48u32.to_le_bytes());
        challenge[48..52].copy_from_slice(&[0; 4]);
        let parsed = parse_challenge(&challenge).unwrap();
        assert_eq!(parsed.server_challenge, [7; 8]);
        assert_eq!(parsed.target_info.len(), 4);
        let a = authenticate(
            &parsed,
            &nt_hash("pw"),
            "Administrator",
            "",
            [1; 8],
            filetime(0),
        );
        assert_eq!(&a[..8], SIGNATURE);
        assert_eq!(a[8..12], 3u32.to_le_bytes());
        assert!(parse_challenge(&a).is_none());
    }
}
