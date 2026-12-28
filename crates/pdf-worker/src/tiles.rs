//! One verified, immutable document per cache. No PDFium handles or crops.
//! The pixel transform depends on the rounded full size, not the view revision.
use pdfx_pdf_worker::wire::Bitmap;
use std::collections::VecDeque;

// Two full-size tiles, or more edge tiles. WebKit retains its own surfaces.
const BYTES: usize = 8 << 20;
const ENTRIES: usize = 64;

#[derive(Default)]
pub struct Tiles {
    entries: VecDeque<(Bitmap, Vec<u8>)>,
    used: usize,
}

impl Tiles {
    pub fn take(&mut self, key: &Bitmap) -> Option<Vec<u8>> {
        let i = self.entries.iter().position(|(tile, _)| {
            tile.page_index == key.page_index
                && tile.full_size == key.full_size
                && tile.tile_origin == key.tile_origin
                && tile.width == key.width
                && tile.height == key.height
        })?;
        let (_, bytes) = self.entries.remove(i)?;
        self.used -= bytes.capacity();
        Some(bytes)
    }

    // The response buffer moves back here only after the pipe is flushed.
    pub fn put(&mut self, key: Bitmap, bytes: Vec<u8>) {
        let cost = bytes.capacity();
        if cost > BYTES {
            return;
        }
        while self.entries.len() >= ENTRIES || self.used + cost > BYTES {
            self.used -= self.entries.pop_front().unwrap().1.capacity();
        }
        self.used += cost;
        self.entries.push_back((key, bytes));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tile(page_index: u32) -> Bitmap {
        Bitmap {
            page_index,
            view_rev: 1,
            full_size: [2048, 2048],
            tile_origin: [0, 0],
            width: 1024,
            height: 1024,
        }
    }

    #[test]
    fn recent_hits_survive_byte_eviction_but_never_alias_another_raster() {
        let mut lru = Tiles::default();
        let cost = 4 << 20;
        for i in 0..(BYTES / cost) as u32 {
            lru.put(tile(i), Vec::with_capacity(cost));
        }
        assert_eq!(lru.used, BYTES);
        assert!(
            lru.take(&Bitmap {
                tile_origin: [1024, 0],
                ..tile(0)
            })
            .is_none()
        );
        assert!(
            lru.take(&Bitmap {
                full_size: [2048, 2049],
                ..tile(0)
            })
            .is_none()
        );
        let hit = lru
            .take(&Bitmap {
                view_rev: 2,
                ..tile(0)
            })
            .unwrap();
        lru.put(tile(0), hit);
        lru.put(tile(6), Vec::with_capacity(cost));
        assert!(lru.take(&tile(1)).is_none());
        assert!(lru.take(&tile(0)).is_some());
        assert_eq!(lru.used, BYTES - cost);
        for i in 7..80 {
            lru.put(tile(i), vec![1; 4]);
        }
        assert_eq!(lru.entries.len(), ENTRIES);
        assert_eq!(lru.used, ENTRIES * 4);
    }
}
