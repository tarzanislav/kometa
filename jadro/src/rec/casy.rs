//! Spresnenie časov slov podľa zvuku.
//!
//! Parakeet dáva časy v krokoch 80 ms, začiatok a koniec vety býva posunutý a slovo pred pauzou siaha
//! až za ňu. Ticho vo zvuku povie, kde slovo naozaj začína a končí. Pod hudbou ticho nie je – vtedy
//! platia úseky reči z VAD.

use super::slova::Slovo;

/// Dĺžka kúska, v ktorom sa meria hlasitosť.
const KUS_MS: i64 = 10;
/// Najkratšia pauza, ktorá mení časy slov.
const PAUZA_MS: i64 = 200;
/// Ako ďaleko smie začiatok alebo koniec slova skočiť k hranici ticha.
const DOSAH_MS: i64 = 600;
/// Najdlhšie slovo – dlhšie je takmer vždy chyba času.
const NAJDLHSIE_MS: i64 = 2_000;

/// Pauzy vo zvuku okna (ms od začiatku celého zvuku). `pcm` = 16 kHz mono, `od` = začiatok okna.
pub fn pauzy(pcm: &[i16], od: i64) -> Vec<(i64, i64)> {
    const N: usize = 16 * KUS_MS as usize;
    let db: Vec<f64> = pcm
        .as_chunks::<N>()
        .0
        .iter()
        .map(|k| {
            let e = k.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / N as f64;
            10.0 * (e + 1.0).log10()
        })
        .collect();
    if db.is_empty() {
        return vec![];
    }
    let mut z = db.clone();
    z.sort_by(f64::total_cmp);
    let p = |q: f64| z[((z.len() - 1) as f64 * q) as usize];
    let (dno, rec) = (p(0.05), p(0.9));
    // pri malom rozdiele (hudba, šum) sa ticho od reči podľa hlasitosti rozoznať nedá
    if rec - dno < 15.0 {
        return vec![];
    }
    let prah = (rec - 25.0).max(dno + 0.25 * (rec - dno)).min(rec - 10.0);
    let mut out = vec![];
    let mut zac = None;
    for (i, x) in db.iter().chain([&f64::INFINITY]).enumerate() {
        match (*x < prah, zac) {
            (true, None) => zac = Some(i),
            (false, Some(a)) => {
                if (i - a) as i64 * KUS_MS >= PAUZA_MS {
                    out.push((od + a as i64 * KUS_MS, od + i as i64 * KUS_MS));
                }
                zac = None;
            }
            _ => {}
        }
    }
    out
}

/// Opraví časy slov podľa páuz (ticho zo zvuku alebo medzery medzi úsekmi reči).
pub fn sprav(slova: &mut [Slovo], pauzy: &[(i64, i64)]) {
    for s in slova.iter_mut() {
        for &(p, q) in pauzy {
            if s.do_ <= p || s.od >= q {
                continue;
            }
            // slovo zasahuje do ticha – patrí na tú stranu, kde ho je viac
            let (pred, za) = ((p - s.od).max(0), (s.do_ - q).max(0));
            if pred == 0 && za == 0 {
                // celé v tichu (tiché slovo): nechá sa
                continue;
            }
            if pred >= za {
                s.do_ = p.max(s.od + 1);
            } else {
                s.od = q.min(s.do_ - 1);
            }
        }
    }
    for i in 0..slova.len() {
        let pred = if i > 0 { slova[i - 1].do_ } else { i64::MIN };
        let za = slova.get(i + 1).map_or(i64::MAX, |s| s.od);
        let s = &mut slova[i];
        // začiatok po pauze: reč začala skôr, než hovorí model
        if let Some(q) = pauzy
            .iter()
            .map(|p| p.1)
            .filter(|&q| q <= s.od && s.od - q <= DOSAH_MS && q >= pred)
            .max()
        {
            s.od = q;
        }
        // koniec pred pauzou: reč skončila neskôr
        if let Some(p) = pauzy
            .iter()
            .map(|p| p.0)
            .filter(|&p| p >= s.do_ && p - s.do_ <= DOSAH_MS && p <= za)
            .min()
        {
            s.do_ = p;
        }
        if s.do_ - s.od > NAJDLHSIE_MS {
            s.do_ = s.od + NAJDLHSIE_MS;
        }
    }
}

#[cfg(test)]
mod testy {
    use super::*;

    fn w(od: i64, do_: i64) -> Slovo {
        Slovo {
            od,
            do_,
            text: "x".into(),
            istota: None,
        }
    }

    fn zvuk(useky: &[(i64, f64)]) -> Vec<i16> {
        useky
            .iter()
            .flat_map(|&(ms, sila)| {
                (0..ms * 16).map(move |i| ((i as f64 * 0.3).sin() * sila) as i16)
            })
            .collect()
    }

    #[test]
    fn najde_ticho_len_ked_je() {
        let z = zvuk(&[
            (500, 8000.0),
            (400, 20.0),
            (600, 8000.0),
            (100, 10.0),
            (300, 8000.0),
        ]);
        assert_eq!(pauzy(&z, 1000), [(1500, 1900)]);
        // pod hudbou nič
        assert!(pauzy(&zvuk(&[(500, 8000.0), (400, 3000.0), (600, 8000.0)]), 0).is_empty());
        assert!(pauzy(&[], 0).is_empty());
    }

    #[test]
    fn slovo_cez_pauzu_a_okraje() {
        let p = [(0, 300), (1000, 1600), (2500, 4000)];
        let mut s = [w(520, 700), w(800, 1550), w(1500, 1900), w(2000, 2200)];
        sprav(&mut s, &p);
        let r: Vec<(i64, i64)> = s.iter().map(|s| (s.od, s.do_)).collect();
        assert_eq!(r, [(300, 700), (800, 1000), (1600, 1900), (2000, 2500)]);
    }
}
