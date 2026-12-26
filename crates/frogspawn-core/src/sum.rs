//! Checksums, by the library that encrypts downloads: it's here already, and
//! uses what the processor has for them.

use aws_lc_rs::digest::{self, Context};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Kind {
    /// Only for telling damage: it's what the servers give.
    Sha1,
    Sha256,
    Sha512,
}

/// A sum that's worked out as its bytes come.
pub(crate) struct Sum(Context);

impl Sum {
    pub(crate) fn new(kind: Kind) -> Sum {
        Sum(Context::new(match kind {
            Kind::Sha1 => &digest::SHA1_FOR_LEGACY_USE_ONLY,
            Kind::Sha256 => &digest::SHA256,
            Kind::Sha512 => &digest::SHA512,
        }))
    }

    pub(crate) fn add(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    /// As it's written: in hexadecimal, small letters.
    pub(crate) fn written(self) -> String {
        let sum = self.0.finish();
        sum.as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

pub(crate) fn sum(kind: Kind, bytes: &[u8]) -> String {
    let mut sum = Sum::new(kind);
    sum.add(bytes);
    sum.written()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_are_right() {
        let abc = |kind| sum(kind, b"abc");
        assert_eq!(abc(Kind::Sha1), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            abc(Kind::Sha256),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(abc(Kind::Sha512).starts_with("ddaf35a193617abacc417349ae204131"));
    }
}
