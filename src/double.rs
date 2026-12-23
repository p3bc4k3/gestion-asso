//! Codes à 6 chiffres des applications d'authentification (RFC 6238 : SHA-1, 30 secondes).
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha1::Sha1;

const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

fn base32(o: &[u8]) -> String {
    let (mut r, mut t, mut n) = (String::new(), 0u32, 0);
    for b in o {
        t = (t << 8) | *b as u32;
        n += 8;
        while n >= 5 {
            n -= 5;
            r.push(ALPHABET[(t >> n) as usize & 31] as char);
        }
    }
    if n > 0 {
        r.push(ALPHABET[(t << (5 - n)) as usize & 31] as char);
    }
    r
}
fn octets(s: &str) -> Vec<u8> {
    let (mut r, mut t, mut n) = (vec![], 0u32, 0);
    for c in s.bytes().filter_map(|c| ALPHABET.iter().position(|a| *a == c)) {
        t = (t << 5) | c as u32;
        n += 5;
        if n >= 8 {
            n -= 8;
            r.push((t >> n) as u8);
        }
    }
    r
}
pub fn nouvelle_cle() -> String {
    let mut o = [0u8; 20];
    rand::rngs::OsRng.fill_bytes(&mut o);
    base32(&o)
}
/// Code de secours : 10 caractères sans lettres ambiguës, soit 50 bits.
pub fn code_secours() -> String {
    let mut o = [0u8; 10];
    rand::rngs::OsRng.fill_bytes(&mut o);
    let c: String = o.iter().map(|b| b"abcdefghjkmnpqrstuvwxyz023456789"[*b as usize & 31] as char).collect();
    format!("{}-{}", &c[..5], &c[5..])
}
pub fn code(cle: &str, pas: i64) -> String {
    let mut m = Hmac::<Sha1>::new_from_slice(&octets(cle)).expect("toute longueur convient");
    m.update(&pas.to_be_bytes());
    let h = m.finalize().into_bytes();
    let i = (h[19] & 15) as usize;
    let n = u32::from_be_bytes([h[i] & 0x7f, h[i + 1], h[i + 2], h[i + 3]]);
    format!("{:06}", n % 1_000_000)
}
pub fn pas_actuel() -> i64 {
    chrono::Utc::now().timestamp() / 30
}
/// Pas de temps du code, s'il est bon. Un pas d'écart est toléré : les horloges ne sont jamais parfaites.
pub fn verifier(cle: &str, saisi: &str) -> Option<i64> {
    let s: String = saisi.chars().filter(|c| !c.is_whitespace()).collect();
    let p = pas_actuel();
    [p, p - 1, p + 1].into_iter().find(|p| code(cle, *p) == s)
}
pub fn adresse(cle: &str, association: &str, email: &str) -> String {
    let e = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    // Certaines applications coupent le nom au « : ».
    let nom = e(&association.replace(':', " "));
    format!("otpauth://totp/{nom}:{}?secret={cle}&issuer={nom}", e(email))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exemples_de_la_norme() {
        let cle = base32(b"12345678901234567890");
        assert_eq!(cle, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        for (t, c) in [(59, "287082"), (1111111109, "081804"), (1234567890, "005924"), (2000000000, "279037")] {
            assert_eq!(code(&cle, t / 30), c);
        }
        assert_eq!(octets(&nouvelle_cle()).len(), 20);
        let p = pas_actuel();
        assert_eq!(verifier(&cle, &format!(" {} ", code(&cle, p))), Some(p));
        assert_eq!(verifier(&cle, &code(&cle, p - 10)), None);
    }
}
