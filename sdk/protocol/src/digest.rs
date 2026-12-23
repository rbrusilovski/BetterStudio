//! The one SHA-256 hex helper every part shares: file and Studio text revisions
//! (decisions 0009 rule 6 and 0010 rule 6) and the 1 KiB digest of long property values
//! (decision 0011 rule 12) all spell a digest the same way.

use std::io::{self, Read, Write};

use sha2::{Digest, Sha256};

/// The SHA-256 of `bytes`, as 64 lowercase hex digits.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// The same for all `from` holds, without having it in memory at once, and how many bytes that was.
pub fn sha256_hex_of(mut from: impl Read) -> io::Result<(String, u64)> {
    let mut hasher = Sha256::new();
    let mut chunk = vec![0; 1 << 18];
    let mut total = 0;
    loop {
        match from.read(&mut chunk) {
            Ok(0) => return Ok((hex(&hasher.finalize()), total)),
            Ok(n) => {
                hasher.update(&chunk[..n]);
                total += n as u64;
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
}

/// The same for all that `write` writes.
pub fn sha256_hex_written(
    write: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<(String, u64)> {
    struct Into(Sha256, u64);

    impl Write for Into {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.update(bytes);
            self.1 += bytes.len() as u64;
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut into = Into(Sha256::new(), 0);
    write(&mut into)?;
    Ok((hex(&into.0.finalize()), into.1))
}

fn hex(digest: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for byte in digest.iter() {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digests_of_known_bytes() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"print(1)\n"),
            "cc42155088fca5730758db72b2a5bca33112a941dfaa2d43098ec422ce4ea213"
        );
        let long = vec![7; 1_000_000];
        assert_eq!(
            sha256_hex_of(&long[..]).unwrap(),
            (sha256_hex(&long), 1_000_000)
        );
        let in_two = |into: &mut dyn Write| {
            into.write_all(&long[..7])?;
            into.write_all(&long[7..])
        };
        assert_eq!(
            sha256_hex_written(in_two).unwrap(),
            (sha256_hex(&long), 1_000_000)
        );
    }
}
