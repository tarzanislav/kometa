//! Aritmetika A cez NEON (ARM64): tá istá ako A cez AVX2 – každý výstup jeden akumulátor s 8
//! dráhami (dva registre po 4) a FMA (`vfmaq_f32`), súčet dráh v poradí .NET
//! ((0+1)+(2+3))+((4+5)+(6+7)), zvyšok riadku po jednom bez FMA. Dlaždice ako pri AVX2.

use std::arch::aarch64::*;

use super::{mierka, sucet8, Vaha, Vrstva};

/// Osem dráh: dráhy 0–3 a 4–7.
type Osem = (float32x4_t, float32x4_t);

/// Osem váh float32.
#[inline(always)]
pub(super) unsafe fn nacitaj_f32(p: *const f32) -> Osem {
    (vld1q_f32(p), vld1q_f32(p.add(4)))
}

/// Osem váh int8: 8 bajtov → 8 × int16 → 2 × 4 × int32 (so znamienkom) → float.
#[inline(always)]
pub(super) unsafe fn nacitaj_i8(p: *const i8) -> Osem {
    let h = vmovl_s8(vld1_s8(p));
    (
        vcvtq_f32_s32(vmovl_s16(vget_low_s16(h))),
        vcvtq_f32_s32(vmovl_high_s16(h)),
    )
}

#[inline(always)]
unsafe fn nula() -> Osem {
    (vdupq_n_f32(0.0), vdupq_n_f32(0.0))
}

/// acc + a·b spojene (FMA) v každej z ôsmich dráh.
#[inline(always)]
unsafe fn fma(acc: Osem, a: Osem, b: Osem) -> Osem {
    (vfmaq_f32(acc.0, a.0, b.0), vfmaq_f32(acc.1, a.1, b.1))
}

#[inline(always)]
unsafe fn drahy(a: Osem) -> [f32; 8] {
    let mut e = [0f32; 8];
    vst1q_f32(e.as_mut_ptr(), a.0);
    vst1q_f32(e.as_mut_ptr().add(4), a.1);
    e
}

/// Súčet dráh a zvyšok riadku od `od` po jednom (bez FMA).
#[inline(always)]
unsafe fn dokonci<V: Vaha>(acc: Osem, x: *const f32, w: *const V, od: usize, dlzka: usize) -> f32 {
    let mut s = sucet8(drahy(acc));
    for j in od..dlzka {
        s += *x.add(j) * (*w.add(j)).f();
    }
    s
}

/// N výstupov (riadky váh za sebou) pre jeden riadok x – každý výstup vlastný akumulátor.
#[inline(always)]
unsafe fn vystupy_n<V: Vaha, const N: usize>(x: *const f32, w: *const V, dlzka: usize) -> [f32; N] {
    let mut a = [nula(); N];
    let mut i = 0;
    while i + 8 <= dlzka {
        let v = nacitaj_f32(x.add(i));
        for (k, ak) in a.iter_mut().enumerate() {
            *ak = fma(*ak, v, V::nacitaj_neon(w.add(k * dlzka + i)));
        }
        i += 8;
    }
    let mut r = [0f32; N];
    for (k, rk) in r.iter_mut().enumerate() {
        *rk = dokonci(a[k], x, w.add(k * dlzka), i, dlzka);
    }
    r
}

/// Dlaždica: `W` výstupov (riadky váh za sebou) × `R` riadkov x (vzdialenosť `krok`) – každý
/// súčin vlastný akumulátor; riadok váh sa načíta raz pre všetky riadky x.
#[inline(always)]
unsafe fn dlazdica<V: Vaha, const W: usize, const R: usize>(
    x: *const f32,
    krok: usize,
    w: *const V,
    dlzka: usize,
) -> [[f32; R]; W] {
    let mut a = [[nula(); R]; W];
    let mut i = 0;
    while i + 8 <= dlzka {
        let mut xv = [nula(); R];
        for (r, xr) in xv.iter_mut().enumerate() {
            *xr = nacitaj_f32(x.add(r * krok + i));
        }
        for (k, ak) in a.iter_mut().enumerate() {
            let v = V::nacitaj_neon(w.add(k * dlzka + i));
            for (r, akr) in ak.iter_mut().enumerate() {
                *akr = fma(*akr, xv[r], v);
            }
        }
        i += 8;
    }
    let mut vysledok = [[0f32; R]; W];
    for (k, vk) in vysledok.iter_mut().enumerate() {
        for (r, vkr) in vk.iter_mut().enumerate() {
            *vkr = dokonci(a[k][r], x.add(r * krok), w.add(k * dlzka), i, dlzka);
        }
    }
    vysledok
}

/// Zapíše dlaždicu: y[(t + r), o + k] = s × mierka + bias.
#[inline(always)]
fn zapis<const W: usize, const R: usize>(
    d: [[f32; R]; W],
    y: &mut [f32],
    t: usize,
    o: usize,
    mierky: Option<&[f32]>,
    v: &Vrstva,
) {
    for (k, dk) in d.iter().enumerate() {
        let (m, b) = (mierka(mierky, o + k), v.posun(o + k));
        for (r, &s) in dk.iter().enumerate() {
            y[(t + r) * v.vystupy + o + k] = s * m + b;
        }
    }
}

/// Všetky riadky x pre `W` výstupov od `o`: po štyroch riadkoch, zvyšok jednou menšou dlaždicou.
#[inline(always)]
unsafe fn stlpec<V: Vaha, const W: usize>(
    x: *const f32,
    n: usize,
    w: *const V,
    mierky: Option<&[f32]>,
    v: &Vrstva,
    y: &mut [f32],
    o: usize,
) {
    let d = v.vstupy;
    let mut t = 0;
    while t + 4 <= n {
        zapis(
            dlazdica::<V, W, 4>(x.add(t * d), d, w, d),
            y,
            t,
            o,
            mierky,
            v,
        );
        t += 4;
    }
    match n - t {
        3 => zapis(
            dlazdica::<V, W, 3>(x.add(t * d), d, w, d),
            y,
            t,
            o,
            mierky,
            v,
        ),
        2 => zapis(
            dlazdica::<V, W, 2>(x.add(t * d), d, w, d),
            y,
            t,
            o,
            mierky,
            v,
        ),
        1 => zapis(
            dlazdica::<V, W, 1>(x.add(t * d), d, w, d),
            y,
            t,
            o,
            mierky,
            v,
        ),
        _ => {}
    }
}

/// y[t, o] = (x[t] · W[o]) × mierka[o] + b[o]; rozmery overil volajúci. Jeden riadok x: osem
/// výstupov naraz; viac riadkov: dlaždice 2 výstupy × 4 riadky (ako cesta AVX2).
#[target_feature(enable = "neon")]
pub(super) unsafe fn linear<V: Vaha>(
    x: &[f32],
    n: usize,
    w: &[V],
    mierky: Option<&[f32]>,
    v: &Vrstva,
    y: &mut [f32],
) {
    let (vstupy, vystupy) = (v.vstupy, v.vystupy);
    let (xp, wp) = (x.as_ptr(), w.as_ptr());
    let mut o = 0;
    if n == 1 {
        while o + 8 <= vystupy {
            let r = vystupy_n::<V, 8>(xp, wp.add(o * vstupy), vstupy);
            zapis(r.map(|s| [s]), y, 0, o, mierky, v);
            o += 8;
        }
    }
    while o + 2 <= vystupy {
        stlpec::<V, 2>(xp, n, wp.add(o * vstupy), mierky, v, y, o);
        o += 2;
    }
    if o < vystupy {
        stlpec::<V, 1>(xp, n, wp.add(o * vstupy), mierky, v, y, o);
    }
}

/// `Kernels.Dot` s 8 dráhami bez FMA (pozornosť); dĺžky rovnaké.
#[target_feature(enable = "neon")]
pub(super) unsafe fn dot(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len();
    let (ap, bp) = (a.as_ptr(), b.as_ptr());
    let mut acc = nula();
    let mut i = 0;
    while i + 8 <= n {
        let (x, y) = (nacitaj_f32(ap.add(i)), nacitaj_f32(bp.add(i)));
        acc = (
            vaddq_f32(acc.0, vmulq_f32(x.0, y.0)),
            vaddq_f32(acc.1, vmulq_f32(x.1, y.1)),
        );
        i += 8;
    }
    dokonci(acc, ap, bp, i, n)
}
