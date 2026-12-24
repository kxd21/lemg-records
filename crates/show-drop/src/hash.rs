//! Dropbox `content_hash`: SHA-256 over the SHA-256 of each 4 MB block.
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

pub const BLOCK: usize = 4 * 1024 * 1024;

#[derive(Clone)]
pub struct ContentHasher {
    overall: Sha256,
    block: Sha256,
    in_block: usize,
    total: u64,
}

impl Default for ContentHasher {
    fn default() -> Self {
        Self { overall: Sha256::new(), block: Sha256::new(), in_block: 0, total: 0 }
    }
}

impl ContentHasher {
    pub fn update(&mut self, mut data: &[u8]) {
        self.total += data.len() as u64;
        while !data.is_empty() {
            let take = data.len().min(BLOCK - self.in_block);
            self.block.update(&data[..take]);
            self.in_block += take;
            data = &data[take..];
            if self.in_block == BLOCK {
                self.close_block();
            }
        }
    }

    fn close_block(&mut self) {
        let done = std::mem::take(&mut self.block).finalize();
        self.overall.update(done);
        self.in_block = 0;
    }

    pub fn bytes(&self) -> u64 {
        self.total
    }

    pub fn finish(mut self) -> String {
        if self.in_block > 0 {
            self.close_block();
        }
        hex::encode(self.overall.finalize())
    }
}

pub fn hash_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = ContentHasher::default();
    let mut buf = vec![0u8; BLOCK];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(hasher.finish());
        }
        hasher.update(&buf[..n]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference(data: &[u8]) -> String {
        let mut all = Vec::new();
        for b in data.chunks(BLOCK) {
            all.extend_from_slice(&Sha256::digest(b));
        }
        hex::encode(Sha256::digest(&all))
    }

    #[test]
    fn matches_the_published_definition_whatever_the_read_size() {
        let data: Vec<u8> = (0..BLOCK * 2 + 12_345).map(|i| (i % 251) as u8).collect();
        let want = reference(&data);
        for step in [1000, BLOCK - 1, BLOCK, BLOCK + 7, data.len()] {
            let mut h = ContentHasher::default();
            data.chunks(step).for_each(|c| h.update(c));
            assert_eq!(h.finish(), want, "step {step}");
        }
        assert_eq!(ContentHasher::default().finish(), reference(&[]));
    }
}
