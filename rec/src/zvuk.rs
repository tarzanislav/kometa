//! Zvuk: surové vzorky s16le, 16 kHz, mono (pripraví ich Kometa cez FFmpeg). Číta sa po oknách, aby
//! dlhý film nebol celý v pamäti.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// Vzoriek za sekundu.
pub const FREKVENCIA: u64 = 16_000;

pub struct Zvuk {
    subor: File,
    vzoriek: u64,
}

impl Zvuk {
    pub fn otvor(cesta: &Path) -> io::Result<Self> {
        let subor = File::open(cesta)?;
        let vzoriek = subor.metadata()?.len() / 2;
        Ok(Self { subor, vzoriek })
    }

    pub fn vzoriek(&self) -> u64 {
        self.vzoriek
    }

    /// Vzorky od `od` po `do_` (za koncom súboru sa skráti).
    pub fn citaj(&mut self, od: u64, do_: u64) -> io::Result<Vec<f32>> {
        let do_ = do_.min(self.vzoriek);
        let od = od.min(do_);
        self.subor.seek(SeekFrom::Start(od * 2))?;
        let mut b = vec![0u8; ((do_ - od) * 2) as usize];
        self.subor.read_exact(&mut b)?;
        Ok(b.as_chunks::<2>()
            .0
            .iter()
            .map(|x| f32::from(i16::from_le_bytes(*x)) / 32768.0)
            .collect())
    }
}

/// Milisekundy na vzorky.
pub fn na_vzorky(ms: i64) -> u64 {
    ms.max(0) as u64 * FREKVENCIA / 1000
}

/// Vzorky na milisekundy.
pub fn na_ms(vzorky: u64) -> i64 {
    (vzorky * 1000 / FREKVENCIA) as i64
}

#[cfg(test)]
mod testy {
    use super::*;

    #[test]
    fn cita_okno_a_skrati_koniec() {
        let p = std::env::temp_dir().join(format!("kometa_rec_zvuk_{}", std::process::id()));
        let b: Vec<u8> = [0i16, 16384, -32768, 8192]
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect();
        std::fs::write(&p, b).unwrap();
        let mut z = Zvuk::otvor(&p).unwrap();
        assert_eq!(z.vzoriek(), 4);
        assert_eq!(z.citaj(1, 3).unwrap(), [0.5, -1.0]);
        assert_eq!(z.citaj(3, 99).unwrap(), [0.25]);
        assert!(z.citaj(50, 99).unwrap().is_empty());
        assert_eq!((na_vzorky(1500), na_ms(24_000)), (24_000, 1500));
        let _ = std::fs::remove_file(&p);
    }
}
