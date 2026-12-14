//! SHASUMS256.txt parsing, OpenPGP signature verification and file hashing.

use super::keys::NODE_RELEASE_KEYS;
use crate::{Error, Result};
use pgp::composed::{Deserializable, DetachedSignature, SignedPublicKey};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read};
use std::path::Path;

/// Parse a `SHASUMS256.txt` body into `(lowercase hex hash, file name)` pairs.
pub fn parse_shasums(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let (hash, rest) = line.split_once(char::is_whitespace)?;
            let name = rest.trim_start().trim_start_matches('*');
            let ok = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
            (ok && !name.is_empty()).then(|| (hash.to_ascii_lowercase(), name.to_string()))
        })
        .collect()
}

/// Expected SHA-256 of `file_name` according to a (verified) SHASUMS256.txt.
pub fn expected_hash(shasums: &str, file_name: &str) -> Result<String> {
    parse_shasums(shasums)
        .into_iter()
        .find(|(_, n)| n == file_name)
        .map(|(h, _)| h)
        .ok_or_else(|| Error::Verification(format!("SHASUMS256.txt has no entry for {file_name}")))
}

/// SHA-256 of a file as lowercase hex.
pub fn sha256_file(path: &Path) -> Result<String> {
    let io = |source| Error::Io {
        path: path.to_path_buf(),
        source,
    };
    let mut f = std::fs::File::open(path).map_err(io)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(io)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// Parse the embedded release keys. Entries that fail to parse are skipped.
fn load_keys() -> Vec<(&'static str, SignedPublicKey)> {
    NODE_RELEASE_KEYS
        .iter()
        .filter_map(|(fpr, armored)| {
            SignedPublicKey::from_string(armored)
                .ok()
                .map(|(k, _)| (*fpr, k))
        })
        .collect()
}

/// Verify the detached signature `sig` (binary or armored) over `data` against the embedded
/// Node.js release keys. Returns the fingerprint (from the key file name) of the signing key.
pub fn verify_node_signature(data: &[u8], sig: &[u8]) -> Result<String> {
    verify_with_keys(data, sig, &load_keys())
}

fn verify_with_keys(
    data: &[u8],
    sig: &[u8],
    keys: &[(&'static str, SignedPublicKey)],
) -> Result<String> {
    let bad = |m: String| Error::Verification(m);
    let sig = if sig.starts_with(b"-----BEGIN") {
        let text = std::str::from_utf8(sig)
            .map_err(|_| bad("signature is not valid UTF-8 armor".into()))?;
        DetachedSignature::from_string(text)
            .map(|(s, _)| s)
            .map_err(|e| bad(format!("could not parse signature: {e}")))?
    } else {
        DetachedSignature::from_bytes(Cursor::new(sig))
            .map_err(|e| bad(format!("could not parse signature: {e}")))?
    };
    if keys.is_empty() {
        return Err(bad("no release keys could be loaded".into()));
    }
    for (fpr, key) in keys {
        let primary_ok = sig.verify(key, data).is_ok();
        if primary_ok
            || key
                .public_subkeys
                .iter()
                .any(|sk| sig.verify(sk, data).is_ok())
        {
            return Ok((*fpr).to_string());
        }
    }
    Err(bad(
        "SHASUMS256.txt signature was not made by any known Node.js release key".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUMS: &[u8] = include_bytes!("fixtures/SHASUMS256.txt");
    const SIG: &[u8] = include_bytes!("fixtures/SHASUMS256.txt.sig");

    #[test]
    fn embedded_keys_all_parse() {
        assert_eq!(load_keys().len(), NODE_RELEASE_KEYS.len());
    }

    #[test]
    fn real_signature_verifies() {
        let fpr = verify_node_signature(SUMS, SIG).expect("fixture signature must verify");
        println!("signed by key file {fpr}");
    }

    #[test]
    fn tampered_data_fails() {
        let mut bad = SUMS.to_vec();
        let i = bad.iter().position(|b| *b == b'9').unwrap();
        bad[i] = b'8';
        let err = verify_node_signature(&bad, SIG).unwrap_err();
        assert!(matches!(err, Error::Verification(_)), "{err}");
    }

    #[test]
    fn garbage_signature_fails() {
        assert!(verify_node_signature(SUMS, b"not a signature").is_err());
        assert!(verify_node_signature(SUMS, &SIG[..SIG.len() - 10]).is_err());
    }

    #[test]
    fn shasums_parsing() {
        let text = std::str::from_utf8(SUMS).unwrap();
        let h = expected_hash(text, "node-v24.12.0-win-x64.zip").unwrap();
        assert_eq!(
            h,
            "9c125f61ae947b52e779095830f9cac267846a043ef7192183c84016aaad2812"
        );
        assert!(expected_hash(text, "node-v24.12.0-nope.zip").is_err());
        assert!(parse_shasums("ABCDEF").is_empty());
        let p = parse_shasums(&format!("{}  *file.zip\n", "A".repeat(64)));
        assert_eq!(p, vec![("a".repeat(64), "file.zip".to_string())]);
    }

    #[test]
    fn sha256_known_value() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    // ---------------------------------------------------------------- more coverage

    const GOOD_HASH: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn armored_sig() -> Vec<u8> {
        let sig = DetachedSignature::from_bytes(Cursor::new(SIG)).unwrap();
        sig.to_armored_bytes(pgp::composed::ArmorOptions::default())
            .unwrap()
    }

    fn signer() -> String {
        verify_node_signature(SUMS, SIG).unwrap()
    }

    #[test]
    fn signer_is_one_of_the_embedded_keys() {
        let fpr = signer();
        assert!(NODE_RELEASE_KEYS.iter().any(|(f, _)| *f == fpr), "{fpr}");
    }

    #[test]
    fn armored_and_binary_signatures_verify_the_same() {
        let armored = armored_sig();
        assert!(armored.starts_with(b"-----BEGIN PGP SIGNATURE-----"));
        assert_eq!(verify_node_signature(SUMS, &armored).unwrap(), signer());
    }

    #[test]
    fn armored_signature_with_windows_line_endings_verifies() {
        let text = String::from_utf8(armored_sig()).unwrap();
        let crlf = text.replace("\r\n", "\n").replace('\n', "\r\n");
        assert_eq!(
            verify_node_signature(SUMS, crlf.as_bytes()).unwrap(),
            signer()
        );
    }

    #[test]
    fn armored_signature_still_checks_the_data() {
        let mut bad = SUMS.to_vec();
        bad[0] ^= 1;
        let err = verify_node_signature(&bad, &armored_sig()).unwrap_err();
        assert!(err.to_string().contains("not made by any known"), "{err}");
    }

    #[test]
    fn broken_armor_is_a_parse_error() {
        let full = String::from_utf8(armored_sig()).unwrap();
        for bad in [
            "-----BEGIN PGP SIGNATURE-----".to_string(),
            "-----BEGIN PGP SIGNATURE-----\n\n-----END PGP SIGNATURE-----\n".to_string(),
            "-----BEGIN PGP SIGNATURE-----\n\n!!!!not base64!!!!\n-----END PGP SIGNATURE-----\n"
                .to_string(),
            full[..full.len() / 2].to_string(),
            full.replace("-----END PGP SIGNATURE-----", ""),
        ] {
            let err = verify_node_signature(SUMS, bad.as_bytes()).unwrap_err();
            assert!(matches!(err, Error::Verification(_)), "{bad:?}: {err}");
        }
    }

    #[test]
    fn armor_that_is_not_utf8_is_refused() {
        let mut bytes = b"-----BEGIN PGP SIGNATURE-----\n".to_vec();
        bytes.extend_from_slice(&[0xff, 0xfe, 0xfd]);
        let err = verify_node_signature(SUMS, &bytes).unwrap_err();
        assert!(err.to_string().contains("UTF-8"), "{err}");
    }

    #[test]
    fn empty_inputs_are_errors() {
        assert!(verify_node_signature(SUMS, b"").is_err());
        assert!(verify_node_signature(b"", b"").is_err());
        // A genuine signature does not cover empty data.
        let err = verify_node_signature(b"", SIG).unwrap_err();
        assert!(err.to_string().contains("not made by any known"), "{err}");
    }

    #[test]
    fn data_tampering_anywhere_is_detected() {
        for i in [
            0,
            1,
            SUMS.len() / 3,
            SUMS.len() / 2,
            SUMS.len() - 2,
            SUMS.len() - 1,
        ] {
            let mut bad = SUMS.to_vec();
            bad[i] ^= 0x01;
            assert!(verify_node_signature(&bad, SIG).is_err(), "byte {i}");
        }
    }

    #[test]
    fn appended_or_removed_data_is_detected() {
        let mut longer = SUMS.to_vec();
        longer.push(b'\n');
        assert!(verify_node_signature(&longer, SIG).is_err());
        assert!(verify_node_signature(&SUMS[..SUMS.len() - 1], SIG).is_err());
        assert!(verify_node_signature(&SUMS[1..], SIG).is_err());
        // Line-ending changes break a binary-document signature as well.
        let text = String::from_utf8_lossy(SUMS).replace('\n', "\r\n");
        assert!(verify_node_signature(text.as_bytes(), SIG).is_err());
    }

    #[test]
    fn every_truncation_of_the_signature_is_rejected_without_panicking() {
        for cut in 0..SIG.len() {
            assert!(
                verify_node_signature(SUMS, &SIG[..cut]).is_err(),
                "signature cut to {cut} bytes verified"
            );
        }
    }

    #[test]
    fn flipping_signature_bytes_never_panics_and_never_changes_the_signer() {
        let want = signer();
        for i in 0..SIG.len() {
            let mut bad = SIG.to_vec();
            bad[i] ^= 0xff;
            // A flip in an unhashed subpacket may legitimately still verify; anything that
            // does must name the same signer.
            if let Ok(fpr) = verify_node_signature(SUMS, &bad) {
                assert_eq!(fpr, want, "flip at {i}");
            }
        }
    }

    #[test]
    fn garbage_signatures_are_verification_errors() {
        for junk in [
            &b"x"[..],
            b"\x00",
            b"\xff\xff\xff\xff",
            b"-----BEGIN",
            &[0u8; 512],
            &[0xffu8; 512],
        ] {
            let err = verify_node_signature(SUMS, junk).unwrap_err();
            assert!(matches!(err, Error::Verification(_)), "{junk:?}: {err}");
        }
    }

    #[test]
    fn a_valid_signature_from_an_unknown_key_is_rejected() {
        let signer = signer();
        let others: Vec<_> = load_keys()
            .into_iter()
            .filter(|(f, _)| *f != signer)
            .collect();
        assert_eq!(others.len(), NODE_RELEASE_KEYS.len() - 1);
        let err = verify_with_keys(SUMS, SIG, &others).unwrap_err();
        assert!(matches!(err, Error::Verification(_)), "{err}");
        assert!(err.to_string().contains("not made by any known"), "{err}");
    }

    #[test]
    fn only_the_signing_key_is_needed() {
        let signer = signer();
        let only: Vec<_> = load_keys()
            .into_iter()
            .filter(|(f, _)| *f == signer)
            .collect();
        assert_eq!(only.len(), 1);
        assert_eq!(verify_with_keys(SUMS, SIG, &only).unwrap(), signer);
    }

    #[test]
    fn no_keys_is_an_error_even_for_a_good_signature() {
        let err = verify_with_keys(SUMS, SIG, &[]).unwrap_err();
        assert!(err.to_string().contains("no release keys"), "{err}");
    }

    #[test]
    fn a_bad_signature_is_reported_before_the_missing_keys() {
        let err = verify_with_keys(SUMS, b"junk", &[]).unwrap_err();
        assert!(
            err.to_string().contains("could not parse signature"),
            "{err}"
        );
    }

    #[test]
    fn embedded_key_table_is_well_formed() {
        let mut seen = std::collections::HashSet::new();
        for (fpr, armored) in NODE_RELEASE_KEYS {
            assert_eq!(fpr.len(), 40, "{fpr}");
            assert!(
                fpr.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase()),
                "{fpr} must be upper-case hex"
            );
            assert!(seen.insert(*fpr), "duplicate {fpr}");
            assert!(armored.contains("BEGIN PGP PUBLIC KEY BLOCK"), "{fpr}");
        }
    }

    #[test]
    fn each_embedded_key_has_the_fingerprint_in_its_name() {
        use pgp::types::KeyDetails;
        for (fpr, key) in load_keys() {
            let actual = format!("{:X}", key.fingerprint());
            assert_eq!(actual, fpr, "key file name does not match its content");
        }
    }

    #[test]
    fn expected_hash_picks_the_exact_file_name() {
        let text = format!(
            "{a}  node-v1-win-x64.zip\n{b}  node-v1-win-x64.zip.sig\n{c} *node-v1-linux.tar.gz\n",
            a = "a".repeat(64),
            b = "b".repeat(64),
            c = "c".repeat(64)
        );
        assert_eq!(
            expected_hash(&text, "node-v1-win-x64.zip").unwrap(),
            "a".repeat(64)
        );
        assert_eq!(
            expected_hash(&text, "node-v1-win-x64.zip.sig").unwrap(),
            "b".repeat(64)
        );
        assert_eq!(
            expected_hash(&text, "node-v1-linux.tar.gz").unwrap(),
            "c".repeat(64)
        );
        for miss in ["node-v1-win-x64", "NODE-V1-WIN-X64.ZIP", "", "zip"] {
            let err = expected_hash(&text, miss).unwrap_err();
            assert!(matches!(err, Error::Verification(_)), "{miss}: {err}");
            assert!(err.to_string().contains("no entry"), "{err}");
        }
    }

    #[test]
    fn expected_hash_uses_the_first_of_duplicate_entries() {
        let text = format!("{}  f.zip\n{}  f.zip\n", "1".repeat(64), "2".repeat(64));
        assert_eq!(expected_hash(&text, "f.zip").unwrap(), "1".repeat(64));
    }

    #[test]
    fn parse_shasums_handles_line_endings_and_separators() {
        let h = "ab".repeat(32);
        for text in [
            format!("{h}  f.zip"),
            format!("{h}  f.zip\n"),
            format!("{h}  f.zip\r\n"),
            format!("{h}\tf.zip"),
            format!("{h} f.zip"),
            format!("{h}   f.zip"),
            format!("{h}  *f.zip"),
            format!("  {h}  f.zip  "),
            format!("\n\n{h}  f.zip\n\n"),
        ] {
            assert_eq!(
                parse_shasums(&text),
                vec![(h.clone(), "f.zip".to_string())],
                "{text:?}"
            );
        }
    }

    #[test]
    fn parse_shasums_keeps_spaces_inside_names_and_lowercases_hashes() {
        let h = "AB".repeat(32);
        let got = parse_shasums(&format!("{h}  my file v1.zip\n"));
        assert_eq!(got, vec![("ab".repeat(32), "my file v1.zip".to_string())]);
    }

    #[test]
    fn parse_shasums_skips_malformed_lines_but_keeps_good_ones() {
        let good = "c".repeat(64);
        let text = format!(
            "{}  short.zip\n{}  long.zip\n{}  nothex.zip\n{good}\n{good}  \n\
             garbage line\n\n{good}  ok.zip\n",
            "a".repeat(63),
            "a".repeat(65),
            "a".repeat(63) + "g",
        );
        assert_eq!(parse_shasums(&text), vec![(good, "ok.zip".to_string())]);
    }

    #[test]
    fn parse_shasums_of_nothing_is_empty() {
        assert!(parse_shasums("").is_empty());
        assert!(parse_shasums("\n\r\n   \n").is_empty());
    }

    #[test]
    fn parse_shasums_strips_every_leading_star() {
        let h = "d".repeat(64);
        assert_eq!(
            parse_shasums(&format!("{h}  **f.zip"))[0].1,
            "f.zip".to_string()
        );
        assert!(parse_shasums(&format!("{h}  ***")).is_empty());
    }

    /// Cheap deterministic fuzz: arbitrary text never panics, and every returned pair is
    /// well formed.
    #[test]
    fn parse_shasums_fuzz_never_panics() {
        let alphabet: Vec<char> = "0123456789abcdefABCDEFg \t\r\n*.-_/\u{e9}\u{0}zip"
            .chars()
            .collect();
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        for _ in 0..3000 {
            let mut s = String::new();
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let len = (x % 200) as usize;
            for _ in 0..len {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                s.push(alphabet[(x % alphabet.len() as u64) as usize]);
            }
            for (hash, name) in parse_shasums(&s) {
                assert_eq!(hash.len(), 64);
                assert!(
                    hash.bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                );
                assert!(!name.is_empty() && !name.starts_with('*'));
            }
        }
    }

    #[test]
    fn sha256_of_nothing_and_of_known_inputs() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(sha256_hex(b"abc"), GOOD_HASH);
    }

    #[test]
    fn sha256_file_matches_sha256_hex_across_buffer_boundaries() {
        let t = tempfile::tempdir().unwrap();
        for len in [
            0usize,
            1,
            255,
            256 * 1024 - 1,
            256 * 1024,
            256 * 1024 + 1,
            700_000,
        ] {
            let data: Vec<u8> = (0..len).map(|i| (i * 31 % 251) as u8).collect();
            let p = t.path().join(format!("f{len}"));
            std::fs::write(&p, &data).unwrap();
            assert_eq!(sha256_file(&p).unwrap(), sha256_hex(&data), "len {len}");
        }
    }

    #[test]
    fn sha256_file_of_a_missing_file_or_directory_is_an_io_error() {
        let t = tempfile::tempdir().unwrap();
        let err = sha256_file(&t.path().join("nope")).unwrap_err();
        assert!(matches!(err, Error::Io { .. }), "{err}");
        assert!(err.to_string().contains("nope"), "{err}");
        let err = sha256_file(t.path()).unwrap_err();
        assert!(matches!(err, Error::Io { .. }), "{err}");
    }

    #[test]
    fn hex_is_lowercase_and_zero_padded() {
        assert_eq!(hex(&[0x00, 0x0a, 0xff]), "000aff");
        assert_eq!(hex(&[]), "");
    }
}
