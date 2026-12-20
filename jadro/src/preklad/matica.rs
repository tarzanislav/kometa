//! Matica váh `[riadky, stĺpce]` – float32 alebo int8 s jednou mierkou na riadok (symetricky, na
//! výstup). Riadky sú výstupy hustej vrstvy alebo tokeny slovníka. Výpočty (násobenie) pridá krok I2.

use crate::chyba::Chyba;

/// Hodnoty matice.
#[derive(Debug, Clone, PartialEq)]
pub enum Vahy {
    F32(Vec<f32>),
    /// hodnota = int8 × mierka riadku
    I8 {
        hodnoty: Vec<i8>,
        mierky: Vec<f32>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Matica {
    riadky: usize,
    stlpce: usize,
    vahy: Vahy,
}

impl Matica {
    pub fn z_f32(hodnoty: Vec<f32>, riadky: usize, stlpce: usize) -> Result<Self, Chyba> {
        over_velkost(hodnoty.len(), riadky, stlpce)?;
        Ok(Self {
            riadky,
            stlpce,
            vahy: Vahy::F32(hodnoty),
        })
    }

    pub fn z_i8(
        hodnoty: Vec<i8>,
        mierky: Vec<f32>,
        riadky: usize,
        stlpce: usize,
    ) -> Result<Self, Chyba> {
        over_velkost(hodnoty.len(), riadky, stlpce)?;
        if mierky.len() != riadky {
            return Err(Chyba::Format(format!(
                "matica int8: {} mierok pre {riadky} riadkov",
                mierky.len()
            )));
        }
        Ok(Self {
            riadky,
            stlpce,
            vahy: Vahy::I8 { hodnoty, mierky },
        })
    }

    pub fn riadky(&self) -> usize {
        self.riadky
    }

    pub fn stlpce(&self) -> usize {
        self.stlpce
    }

    pub fn vahy(&self) -> &Vahy {
        &self.vahy
    }

    pub fn je_int8(&self) -> bool {
        matches!(self.vahy, Vahy::I8 { .. })
    }

    /// Jeden riadok ako float32 (vektor tokenu); `vystup` má dĺžku počtu stĺpcov.
    pub fn riadok(&self, riadok: usize, vystup: &mut [f32]) {
        let rozsah = riadok * self.stlpce..(riadok + 1) * self.stlpce;
        match &self.vahy {
            Vahy::F32(hodnoty) => vystup.copy_from_slice(&hodnoty[rozsah]),
            Vahy::I8 { hodnoty, mierky } => {
                let mierka = mierky[riadok];
                for (v, &h) in vystup.iter_mut().zip(&hodnoty[rozsah]) {
                    *v = f32::from(h) * mierka;
                }
            }
        }
    }
}

fn over_velkost(dlzka: usize, riadky: usize, stlpce: usize) -> Result<(), Chyba> {
    if riadky.checked_mul(stlpce) != Some(dlzka) {
        return Err(Chyba::Format(format!(
            "matica: {dlzka} hodnôt nie je {riadky} × {stlpce}"
        )));
    }
    Ok(())
}
