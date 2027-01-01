//! Okná na prepis: úseky reči z VAD sa spájajú do okien najviac 28 s, rezy sú v pauzách.

use super::slova::Slovo;

/// Najdlhšie okno (modely sú na 30 s).
pub const NAJVIAC_MS: i64 = 28_000;
/// Dlhšia pauza okno ukončí.
const PAUZA_MS: i64 = 2_000;

/// Okno zvuku a úseky reči v ňom (ms).
#[derive(Clone, Debug, PartialEq)]
pub struct Okno {
    pub od: i64,
    pub do_: i64,
    pub rec: Vec<(i64, i64)>,
}

/// Spojí úseky reči do okien.
pub fn spoj(useky: &[(i64, i64)]) -> Vec<Okno> {
    let mut out: Vec<Okno> = vec![];
    for &(od, do_) in useky {
        match out.last_mut() {
            Some(o) if od - o.do_ <= PAUZA_MS && do_ - o.od <= NAJVIAC_MS => {
                // okraje úsekov sa môžu prekryť
                let od = od.max(o.do_);
                if do_ > od {
                    o.rec.push((od, do_));
                    o.do_ = do_;
                }
            }
            p => {
                let od = p.map_or(od, |o| od.max(o.do_));
                if do_ > od {
                    out.push(Okno {
                        od,
                        do_,
                        rec: vec![(od, do_)],
                    });
                }
            }
        }
    }
    out
}

/// Najkratšia časť pri novom pokuse.
const CAST_MS: i64 = 1_500;

/// Rozdelí okno na dve na overenie podozrivého prepisu – v najväčšej pauze (medzi úsekmi reči alebo
/// slovami časového modelu) čo najbližšie k stredu. `None` = nie je kde.
pub fn rozpol(o: &Okno, slova: &[Slovo]) -> Option<[Okno; 2]> {
    let pauzy = o
        .rec
        .windows(2)
        .map(|w| (w[0].1, w[1].0))
        .chain(slova.windows(2).map(|w| (w[0].do_, w[1].od)))
        .filter(|p| p.1 >= p.0 && p.0 - o.od >= CAST_MS && o.do_ - p.1 >= CAST_MS);
    let stred = (o.od + o.do_) as f64 / 2.0;
    let dlzka = (o.do_ - o.od) as f64;
    let (a, b) = pauzy.max_by(|x, y| {
        let cena = |p: &(i64, i64)| {
            ((p.1 - p.0) as f64).min(1000.0) / 1000.0
                - ((p.0 + p.1) as f64 / 2.0 - stred).abs() / dlzka
        };
        cena(x).total_cmp(&cena(y))
    })?;
    let rez = (a + b) / 2;
    let cast = |od: i64, do_: i64| Okno {
        od,
        do_,
        rec: o
            .rec
            .iter()
            .map(|r| (r.0.max(od), r.1.min(do_)))
            .filter(|r| r.1 > r.0)
            .collect(),
    };
    Some([cast(o.od, rez), cast(rez, o.do_)])
}

#[cfg(test)]
mod testy {
    use super::*;

    #[test]
    fn spaja_kratke_a_rata_s_pauzou() {
        let o = spoj(&[
            (0, 5_000),
            (4_900, 9_000),
            (10_000, 27_000),
            (27_500, 30_000),
            (40_000, 41_000),
        ]);
        let r: Vec<(i64, i64)> = o.iter().map(|o| (o.od, o.do_)).collect();
        assert_eq!(r, [(0, 27_000), (27_500, 30_000), (40_000, 41_000)]);
        assert_eq!(o[0].rec, [(0, 5_000), (5_000, 9_000), (10_000, 27_000)]);
    }

    #[test]
    fn rozpoli_v_pauze() {
        let o = &spoj(&[(0, 9_000), (10_000, 20_000)])[0];
        let [a, b] = rozpol(o, &[]).unwrap();
        assert_eq!((a.do_, b.od), (9_500, 9_500));
        assert!(rozpol(&spoj(&[(0, 2_000)])[0], &[]).is_none());
    }
}
