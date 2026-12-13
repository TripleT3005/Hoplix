use aws_lc_rs::digest;
use tokio::io::AsyncReadExt;

use crate::key_value::from_hex;
use crate::{Error, ErrorKind, FileSystem, Result};

// Constants

const BUFFER_SIZE: usize = 128 * 1024;

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HashAlgorithm {
    Sha256,
    Sha1,
    Md5,
    Crc32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChecksumMode {
    Off,
    #[default]
    WhenSupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verification {
    Matched(HashAlgorithm),
    SizeChecked,
    Mismatch(Option<HashAlgorithm>),
}

pub struct Hasher {
    state: HasherState,
}

enum HasherState {
    Digest(digest::Context),
    Md5(md5::Context),
    Crc32(crc32fast::Hasher),
}

// Algorithms

impl HashAlgorithm {
    pub const PREFERENCE: [Self; 4] = [Self::Sha256, Self::Sha1, Self::Md5, Self::Crc32];

    pub fn name(self) -> &'static str {
        match self {
            Self::Sha256 => "SHA-256",
            Self::Sha1 => "SHA-1",
            Self::Md5 => "MD5",
            Self::Crc32 => "CRC32",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Sha256 => "sha256",
            Self::Sha1 => "sha1",
            Self::Md5 => "md5",
            Self::Crc32 => "crc32",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::PREFERENCE
            .into_iter()
            .find(|algorithm| algorithm.key() == key)
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.trim().to_ascii_uppercase().replace('_', "-");
        match name.as_str() {
            "SHA-256" | "SHA256" => Some(Self::Sha256),
            "SHA-1" | "SHA1" => Some(Self::Sha1),
            "MD5" => Some(Self::Md5),
            "CRC32" | "CRC-32" | "CRC" => Some(Self::Crc32),
            _ => None,
        }
    }

    pub fn digest(self, data: &[u8]) -> Vec<u8> {
        let mut hasher = Hasher::new(self);
        hasher.update(data);
        hasher.finish()
    }

    pub fn best_common(left: &[Self], right: &[Self]) -> Option<Self> {
        Self::PREFERENCE
            .into_iter()
            .find(|algorithm| left.contains(algorithm) && right.contains(algorithm))
    }
}

impl ChecksumMode {
    pub const ALL: [Self; 2] = [Self::Off, Self::WhenSupported];

    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::WhenSupported => "supported",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.key() == key)
    }
}

impl Verification {
    pub fn is_mismatch(self) -> bool {
        matches!(self, Self::Mismatch(_))
    }

    pub fn combine(self, other: Self) -> Self {
        match (self, other) {
            (Self::Mismatch(algorithm), _) | (_, Self::Mismatch(algorithm)) => {
                Self::Mismatch(algorithm)
            }
            (Self::SizeChecked, _) | (_, Self::SizeChecked) => Self::SizeChecked,
            (Self::Matched(first), Self::Matched(second)) if first == second => {
                Self::Matched(first)
            }
            (Self::Matched(first), Self::Matched(second)) => {
                let weaker = HashAlgorithm::PREFERENCE
                    .into_iter()
                    .rev()
                    .find(|algorithm| *algorithm == first || *algorithm == second)
                    .unwrap_or(first);
                Self::Matched(weaker)
            }
        }
    }

    pub fn key(self) -> String {
        match self {
            Self::Matched(algorithm) => format!("matched:{}", algorithm.key()),
            Self::SizeChecked => "size".to_string(),
            Self::Mismatch(Some(algorithm)) => format!("mismatch:{}", algorithm.key()),
            Self::Mismatch(None) => "mismatch:size".to_string(),
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key.split_once(':') {
            None if key == "size" => Some(Self::SizeChecked),
            Some(("matched", algorithm)) => HashAlgorithm::from_key(algorithm).map(Self::Matched),
            Some(("mismatch", "size")) => Some(Self::Mismatch(None)),
            Some(("mismatch", algorithm)) => {
                HashAlgorithm::from_key(algorithm).map(|found| Self::Mismatch(Some(found)))
            }
            _ => None,
        }
    }
}

// Hashing

impl Hasher {
    pub fn new(algorithm: HashAlgorithm) -> Self {
        let state = match algorithm {
            HashAlgorithm::Sha256 => HasherState::Digest(digest::Context::new(&digest::SHA256)),
            HashAlgorithm::Sha1 => {
                HasherState::Digest(digest::Context::new(&digest::SHA1_FOR_LEGACY_USE_ONLY))
            }
            HashAlgorithm::Md5 => HasherState::Md5(md5::Context::new()),
            HashAlgorithm::Crc32 => HasherState::Crc32(crc32fast::Hasher::new()),
        };
        Self { state }
    }

    pub fn update(&mut self, data: &[u8]) {
        match &mut self.state {
            HasherState::Digest(context) => context.update(data),
            HasherState::Md5(md5) => md5.consume(data),
            HasherState::Crc32(crc) => crc.update(data),
        }
    }

    pub fn finish(self) -> Vec<u8> {
        match self.state {
            HasherState::Digest(context) => context.finish().as_ref().to_vec(),
            HasherState::Md5(md5) => md5.finalize().0.to_vec(),
            HasherState::Crc32(crc) => crc.finalize().to_be_bytes().to_vec(),
        }
    }
}

// Hex

pub fn parse_hex_digest(text: &str, algorithm: HashAlgorithm) -> Option<Vec<u8>> {
    let text = text.trim().to_ascii_lowercase();
    if algorithm == HashAlgorithm::Crc32 {
        let digits = text.strip_prefix("0x").unwrap_or(&text);
        if digits.is_empty() || digits.len() > 8 {
            return None;
        }
        return u32::from_str_radix(digits, 16)
            .ok()
            .map(|value| value.to_be_bytes().to_vec());
    }
    from_hex(&text).filter(|bytes| bytes.len() == digest_length(algorithm))
}

fn digest_length(algorithm: HashAlgorithm) -> usize {
    match algorithm {
        HashAlgorithm::Sha256 => 32,
        HashAlgorithm::Sha1 => 20,
        HashAlgorithm::Md5 => 16,
        HashAlgorithm::Crc32 => 4,
    }
}

// Files

pub async fn hash_file(
    file_system: &dyn FileSystem,
    path: &str,
    algorithm: HashAlgorithm,
) -> Result<Vec<u8>> {
    let mut reader = file_system.open_read(path, 0).await?;
    let mut hasher = Hasher::new(algorithm);
    let mut buffer = vec![0; BUFFER_SIZE];
    loop {
        let read = reader
            .read(&mut buffer)
            .await
            .map_err(|error| Error::from_io(&error, path))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finish())
}

pub async fn checksum_algorithms(file_system: &dyn FileSystem) -> Vec<HashAlgorithm> {
    if file_system.is_remote() {
        file_system.checksum_algorithms().await
    } else {
        HashAlgorithm::PREFERENCE.to_vec()
    }
}

pub async fn file_checksum(
    file_system: &dyn FileSystem,
    path: &str,
    algorithm: HashAlgorithm,
) -> Result<Vec<u8>> {
    if file_system.is_remote() {
        file_system.checksum(path, algorithm).await
    } else {
        hash_file(file_system, path, algorithm).await
    }
}

pub async fn verify_copy(
    source: &dyn FileSystem,
    source_path: &str,
    target: &dyn FileSystem,
    target_path: &str,
    size: u64,
) -> Result<Verification> {
    let copied = target.metadata(target_path).await?;
    if copied.size.is_some_and(|copied| copied != size) {
        return Ok(Verification::Mismatch(None));
    }
    let source_algorithms = checksum_algorithms(source).await;
    let target_algorithms = checksum_algorithms(target).await;
    let candidates = HashAlgorithm::PREFERENCE.into_iter().filter(|algorithm| {
        source_algorithms.contains(algorithm) && target_algorithms.contains(algorithm)
    });
    for algorithm in candidates {
        let source_hash = file_checksum(source, source_path, algorithm).await;
        let target_hash = file_checksum(target, target_path, algorithm).await;
        match (source_hash, target_hash) {
            (Ok(first), Ok(second)) if first == second => {
                return Ok(Verification::Matched(algorithm));
            }
            (Ok(_), Ok(_)) => return Ok(Verification::Mismatch(Some(algorithm))),
            (Err(error), _) | (_, Err(error)) if error.kind() == ErrorKind::NotFound => {
                return Err(error);
            }
            _ => {}
        }
    }
    Ok(Verification::SizeChecked)
}

pub fn unsupported(path: &str) -> Error {
    Error::new(ErrorKind::Other, format!("{path}: checksums unsupported"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LocalFileSystem;
    use crate::key_value::to_hex;

    fn digest_hex(algorithm: HashAlgorithm, data: &[u8]) -> String {
        to_hex(&algorithm.digest(data))
    }

    #[test]
    fn md5_matches_the_rfc_test_vectors() {
        for (input, expected) in [
            ("", "d41d8cd98f00b204e9800998ecf8427e"),
            ("a", "0cc175b9c0f1b6a831c399e269772661"),
            ("abc", "900150983cd24fb0d6963f7d28e17f72"),
            ("message digest", "f96b697d7cb7938d525a2f31aaf161d0"),
            (
                "abcdefghijklmnopqrstuvwxyz",
                "c3fcd3d76192e4007dfb496cca67e13b",
            ),
            (
                "12345678901234567890123456789012345678901234567890123456789012345678901234567890",
                "57edf4a22be3c955ac49da2e2107b67a",
            ),
        ] {
            assert_eq!(digest_hex(HashAlgorithm::Md5, input.as_bytes()), expected);
        }
    }

    #[test]
    fn md5_handles_split_updates() {
        let data: Vec<u8> = (0..1000u32).map(|index| (index % 251) as u8).collect();
        let whole = HashAlgorithm::Md5.digest(&data);
        for split in [1, 55, 56, 63, 64, 65, 129, 999] {
            let mut hasher = Hasher::new(HashAlgorithm::Md5);
            for part in data.chunks(split) {
                hasher.update(part);
            }
            assert_eq!(hasher.finish(), whole, "{split}");
        }
    }

    #[test]
    fn crc32_sha1_and_sha256_match_known_vectors() {
        assert_eq!(digest_hex(HashAlgorithm::Crc32, b"123456789"), "cbf43926");
        assert_eq!(
            digest_hex(
                HashAlgorithm::Crc32,
                b"The quick brown fox jumps over the lazy dog"
            ),
            "414fa339"
        );
        assert_eq!(digest_hex(HashAlgorithm::Crc32, b""), "00000000");
        assert_eq!(
            digest_hex(HashAlgorithm::Sha1, b"abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            digest_hex(HashAlgorithm::Sha256, b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            digest_hex(HashAlgorithm::Sha256, b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn hex_digests_parse_per_algorithm() {
        assert_eq!(
            parse_hex_digest("CBF43926", HashAlgorithm::Crc32),
            Some(vec![0xcb, 0xf4, 0x39, 0x26])
        );
        assert_eq!(
            parse_hex_digest("1a2b", HashAlgorithm::Crc32),
            Some(vec![0, 0, 0x1a, 0x2b])
        );
        assert_eq!(
            parse_hex_digest("900150983CD24FB0D6963F7D28E17F72", HashAlgorithm::Md5),
            Some(HashAlgorithm::Md5.digest(b"abc"))
        );
        assert_eq!(parse_hex_digest("abcd", HashAlgorithm::Md5), None);
        assert_eq!(parse_hex_digest("zz", HashAlgorithm::Sha1), None);
    }

    #[test]
    fn names_keys_and_results_round_trip() {
        for algorithm in HashAlgorithm::PREFERENCE {
            assert_eq!(HashAlgorithm::from_key(algorithm.key()), Some(algorithm));
            assert_eq!(HashAlgorithm::from_name(algorithm.name()), Some(algorithm));
        }
        assert_eq!(
            HashAlgorithm::from_name("sha_256"),
            Some(HashAlgorithm::Sha256)
        );
        for verification in [
            Verification::Matched(HashAlgorithm::Md5),
            Verification::SizeChecked,
            Verification::Mismatch(None),
            Verification::Mismatch(Some(HashAlgorithm::Sha1)),
        ] {
            assert_eq!(
                Verification::from_key(&verification.key()),
                Some(verification)
            );
        }
        assert_eq!(Verification::from_key("matched:whirlpool"), None);
        assert_eq!(
            HashAlgorithm::best_common(
                &[HashAlgorithm::Md5, HashAlgorithm::Sha1],
                &HashAlgorithm::PREFERENCE
            ),
            Some(HashAlgorithm::Sha1)
        );
        assert_eq!(
            Verification::Matched(HashAlgorithm::Sha256)
                .combine(Verification::Matched(HashAlgorithm::Md5)),
            Verification::Matched(HashAlgorithm::Md5)
        );
        assert_eq!(
            Verification::Matched(HashAlgorithm::Sha256).combine(Verification::SizeChecked),
            Verification::SizeChecked
        );
        assert!(
            Verification::SizeChecked
                .combine(Verification::Mismatch(None))
                .is_mismatch()
        );
    }

    #[tokio::test]
    async fn local_copies_verify_with_sha256() {
        let directory =
            std::env::temp_dir().join(format!("hoplix-checksum-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("creating failed");
        let first = directory.join("first.bin");
        let second = directory.join("second.bin");
        std::fs::write(&first, b"same content").expect("writing failed");
        std::fs::write(&second, b"same content").expect("writing failed");
        let local = LocalFileSystem;
        let (first, second) = (
            first.to_string_lossy().into_owned(),
            second.to_string_lossy().into_owned(),
        );
        assert_eq!(
            verify_copy(&local, &first, &local, &second, 12).await,
            Ok(Verification::Matched(HashAlgorithm::Sha256))
        );
        std::fs::write(&second, b"same CONTENT").expect("writing failed");
        assert_eq!(
            verify_copy(&local, &first, &local, &second, 12).await,
            Ok(Verification::Mismatch(Some(HashAlgorithm::Sha256)))
        );
        std::fs::write(&second, b"short").expect("writing failed");
        assert_eq!(
            verify_copy(&local, &first, &local, &second, 12).await,
            Ok(Verification::Mismatch(None))
        );
        assert_eq!(
            hash_file(&local, &first, HashAlgorithm::Md5).await,
            Ok(HashAlgorithm::Md5.digest(b"same content"))
        );
        std::fs::remove_dir_all(directory).expect("cleaning up failed");
    }
}
