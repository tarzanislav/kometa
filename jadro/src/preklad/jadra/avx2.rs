//! Aritmetika A cez AVX2 + FMA (x86-64) – ako `RowKernels` z IRIS: každý výstup jeden akumulátor
//! s 8 dráhami a FMA, súčet dráh v poradí .NET, zvyšok riadku po jednom bez FMA. Rýchlosť dávajú
//! súčiny vedľa seba: osem výstupov pre jeden riadok x (greedy – viac súbežných čítaní pamäte),
//! alebo dlaždica 2 výstupy × 4 riadky x (lúč, kóder, dávka viet) – riadok váh sa číta raz pre
//! všetky riadky. Poradie sčítania každého súčinu je to isté, nech sa počíta čokoľvek vedľa neho.

use std::arch::x86_64::*;

use super::{mierka, sucet8, Vaha, Vrstva};

/// Osem váh float32 do registra.
#[inline(always)]
pub(super) unsafe fn nacitaj_f32(p: *const f32) -> __m256 {
    _mm256_loadu_ps(p)
}

/// Osem váh int8: 8 bajtov → 8 × int32 (so znamienkom) → 8 × float, bez medzikroku cez pamäť.
#[inline(always)]
pub(super) unsafe fn nacitaj_i8(p: *const i8) -> __m256 {
    _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(p as *const __m128i)))
}

#[inline(always)]
unsafe fn drahy(a: __m256) -> [f32; 8] {
    let mut e = [0f32; 8];
    _mm256_storeu_ps(e.as_mut_ptr(), a);
    e
}

/// Súčet dráh a zvyšok riadku od `od` po jednom (bez FMA).
#[inline(always)]
unsafe fn dokonci<V: Vaha>(
    acc: __m256,
    x: *const f32,
    w: *const V,
    od: usize,
    dlzka: usize,
) -> f32 {
    let mut s = sucet8(drahy(acc));
    for j in od..dlzka {
        s += *x.add(j) * (*w.add(j)).f();
    }
    s
}

/// N výstupov (riadky váh za sebou) pre jeden riadok x – každý výstup vlastný akumulátor.
#[inline(always)]
unsafe fn vystupy_n<V: Vaha, const N: usize>(x: *const f32, w: *const V, dlzka: usize) -> [f32; N] {
    let mut a = [_mm256_setzero_ps(); N];
    let mut i = 0;
    while i + 8 <= dlzka {
        let v = _mm256_loadu_ps(x.add(i));
        for (k, ak) in a.iter_mut().enumerate() {
            *ak = _mm256_fmadd_ps(v, V::nacitaj_avx(w.add(k * dlzka + i)), *ak);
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
    let mut a = [[_mm256_setzero_ps(); R]; W];
    let mut i = 0;
    while i + 8 <= dlzka {
        let mut xv = [_mm256_setzero_ps(); R];
        for (r, xr) in xv.iter_mut().enumerate() {
            *xr = _mm256_loadu_ps(x.add(r * krok + i));
        }
        for (k, ak) in a.iter_mut().enumerate() {
            let v = V::nacitaj_avx(w.add(k * dlzka + i));
            for (r, akr) in ak.iter_mut().enumerate() {
                *akr = _mm256_fmadd_ps(xv[r], v, *akr);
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
/// výstupov naraz (viac súbežných čítaní pamäte); viac riadkov: dlaždice 2 výstupy × 4 riadky.
#[target_feature(enable = "avx2,fma")]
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
#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn dot(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len();
    let (ap, bp) = (a.as_ptr(), b.as_ptr());
    let mut acc = _mm256_setzero_ps();
    let mut i = 0;
    while i + 8 <= n {
        acc = _mm256_add_ps(
            acc,
            _mm256_mul_ps(_mm256_loadu_ps(ap.add(i)), _mm256_loadu_ps(bp.add(i))),
        );
        i += 8;
    }
    dokonci(acc, ap, bp, i, n)
}
