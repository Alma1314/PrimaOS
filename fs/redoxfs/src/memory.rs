//! Exact in-memory block access. The bytes are a raw RedoxFS volume.
use crate::{BLOCK_SIZE, Disk};
use alloc::vec::Vec;
use syscall::error::{EIO, ENOSPC, Error, Result};

pub const VOLUME_BYTES: usize = 384 * BLOCK_SIZE as usize;

pub struct MemoryDisk<B>(pub B);

/// A raw disk's RAM representation, with zero blocks elided and each other
/// block stored as an LZ4 block. This is private memory, never a disk format.
/// Fixed slot storage prevents per-write metadata allocation. Payload growth
/// uses fallible allocation; an error may follow earlier block writes, so the
/// owning filesystem must apply its uncertain-I/O failure rule.
pub struct CompactDisk {
    blocks: Vec<Option<Vec<u8>>>,
}
impl CompactDisk {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != VOLUME_BYTES {
            return Err(Error::new(EIO));
        }
        let mut blocks = Vec::new();
        blocks
            .try_reserve_exact(VOLUME_BYTES / BLOCK_SIZE as usize)
            .map_err(|_| Error::new(ENOSPC))?;
        blocks.resize_with(VOLUME_BYTES / BLOCK_SIZE as usize, || None);
        let mut disk = Self { blocks };
        for (i, bytes) in bytes
            .as_chunks::<{ BLOCK_SIZE as usize }>()
            .0
            .iter()
            .enumerate()
        {
            disk.store_block(i, bytes)?;
        }
        Ok(disk)
    }

    pub fn resident_bytes(&self) -> usize {
        self.blocks.capacity() * core::mem::size_of::<Option<Vec<u8>>>()
            + self
                .blocks
                .iter()
                .flatten()
                .map(Vec::capacity)
                .sum::<usize>()
    }

    fn read_block(&self, index: usize, out: &mut [u8]) -> Result<()> {
        if let Some(bytes) = &self.blocks[index] {
            if lz4_flex::block::decompress_into(bytes, out).map_err(|_| Error::new(EIO))?
                != BLOCK_SIZE as usize
            {
                return Err(Error::new(EIO));
            }
        } else {
            out.fill(0);
        }
        Ok(())
    }

    fn store_block(&mut self, index: usize, bytes: &[u8]) -> Result<()> {
        if bytes.iter().all(|byte| *byte == 0) {
            self.blocks[index] = None;
            return Ok(());
        }
        let mut scratch = [0; lz4_flex::block::get_maximum_output_size(BLOCK_SIZE as usize)];
        let size =
            lz4_flex::block::compress_into(bytes, &mut scratch).map_err(|_| Error::new(EIO))?;
        let mut encoded = Vec::new();
        encoded
            .try_reserve_exact(size)
            .map_err(|_| Error::new(ENOSPC))?;
        encoded.extend_from_slice(&scratch[..size]);
        self.blocks[index] = Some(encoded);
        Ok(())
    }
}

impl Disk for CompactDisk {
    unsafe fn read_at(&mut self, block: u64, out: &mut [u8]) -> Result<usize> {
        range(block, out.len(), VOLUME_BYTES)?;
        for (i, chunk) in out.chunks_mut(BLOCK_SIZE as usize).enumerate() {
            if chunk.len() == BLOCK_SIZE as usize {
                self.read_block(block as usize + i, chunk)?;
            } else {
                let mut bytes = [0; BLOCK_SIZE as usize];
                self.read_block(block as usize + i, &mut bytes)?;
                chunk.copy_from_slice(&bytes[..chunk.len()]);
            }
        }
        Ok(out.len())
    }
    unsafe fn write_at(&mut self, block: u64, data: &[u8]) -> Result<usize> {
        range(block, data.len(), VOLUME_BYTES)?;
        for (i, chunk) in data.chunks(BLOCK_SIZE as usize).enumerate() {
            if chunk.len() == BLOCK_SIZE as usize {
                self.store_block(block as usize + i, chunk)?;
            } else {
                let mut bytes = [0; BLOCK_SIZE as usize];
                self.read_block(block as usize + i, &mut bytes)?;
                bytes[..chunk.len()].copy_from_slice(chunk);
                self.store_block(block as usize + i, &bytes)?;
            }
        }
        Ok(data.len())
    }
    // Explicit volatile-memory barrier; no persistent-media claim.
    fn sync(&mut self) -> Result<()> {
        Ok(())
    }

    fn size(&mut self) -> Result<u64> {
        Ok(VOLUME_BYTES as u64)
    }
}
impl<B: AsRef<[u8]> + AsMut<[u8]>> Disk for MemoryDisk<B> {
    unsafe fn read_at(&mut self, block: u64, out: &mut [u8]) -> Result<usize> {
        let range = range(block, out.len(), self.0.as_ref().len())?;
        out.copy_from_slice(&self.0.as_ref()[range]);
        Ok(out.len())
    }
    unsafe fn write_at(&mut self, block: u64, data: &[u8]) -> Result<usize> {
        let range = range(block, data.len(), self.0.as_ref().len())?;
        self.0.as_mut()[range].copy_from_slice(data);
        Ok(data.len())
    }
    // Explicit volatile-memory barrier; no persistent-media claim.
    fn sync(&mut self) -> Result<()> {
        Ok(())
    }

    fn size(&mut self) -> Result<u64> {
        Ok(self.0.as_ref().len() as u64)
    }
}

pub(crate) fn range(block: u64, bytes: usize, capacity: usize) -> Result<core::ops::Range<usize>> {
    let start = block
        .checked_mul(BLOCK_SIZE)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or(Error::new(EIO))?;
    let end = start
        .checked_add(bytes)
        .filter(|n| *n <= capacity)
        .ok_or(Error::new(EIO))?;
    Ok(start..end)
}

/// Expand a build-time LZ4 block into an exactly sized private volume. Mount
/// validation is still required; compression does not establish validity.
pub fn load_seed(seed: &[u8], destination: &mut [u8]) -> Result<()> {
    if destination.len() != VOLUME_BYTES {
        return Err(Error::new(EIO));
    }
    match lz4_flex::block::decompress_into(seed, destination) {
        Ok(bytes) if bytes == destination.len() => Ok(()),
        _ => Err(Error::new(EIO)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    #[test]
    fn compact_memory_preserves_raw_bytes_partial_blocks_zeroing_and_bounds() {
        let mut original = vec![0; VOLUME_BYTES];
        for (i, byte) in original[4096..3 * 4096].iter_mut().enumerate() {
            *byte = (i ^ (i >> 4)) as u8;
        }
        let mut disk = CompactDisk::from_bytes(&original).unwrap();
        assert!(disk.resident_bytes() < 32 * 1024);
        let mut out = vec![0xff; VOLUME_BYTES];
        // SAFETY: owned slices and the fixed in-memory volume, no DMA.
        unsafe {
            assert_eq!(disk.read_at(0, &mut out), Ok(out.len()));
            assert!(out == original);
            disk.write_at(1, &[0x5a; 4096 + 17]).unwrap();
            original[4096..8192 + 17].fill(0x5a);
            disk.write_at(0, &[0; 8192]).unwrap();
            original[..8192].fill(0);
            disk.read_at(0, &mut out).unwrap();
            assert!(out == original);
            let mut tail = [0; 19];
            disk.read_at(2, &mut tail).unwrap();
            assert_eq!(tail.as_slice(), &original[8192..8192 + 19]);
            assert!(disk.read_at(u64::MAX, &mut tail).is_err());
            assert!(disk.write_at((VOLUME_BYTES / 4096) as u64, &[1]).is_err());
            disk.read_at(0, &mut out).unwrap();
            assert!(out == original);
        }
        assert!(CompactDisk::from_bytes(&original[..4096]).is_err());
    }
}
