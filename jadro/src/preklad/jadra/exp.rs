//! e^x pre log-softmax presne ako `Vector256.Exp(Vector256<float>)` v .NET 10, ktorý používa IRIS
//! (`Kernels.SumExp`): počíta v double, výsledok zaokrúhli na float.
//!
//! Prepis `VectorMath.ExpSingle` z .NET (dotnet/runtime, vetva release/10.0,
//! `src/libraries/System.Private.CoreLib/src/System/Runtime/Intrinsics/VectorMath.cs`),
//! © .NET Foundation and Contributors, licencia MIT. Ten je podľa `vrs4_expf` z amd/aocl-libm-ose,
//! © 2019-2022 Advanced Micro Devices, Inc. All rights reserved., licencia BSD-3-Clause.
//! Plné znenia oboch licencií sú v `licencie/dotnet-ExpSingle.txt` (a v `THIRD-PARTY-LICENSES.md`).
//!
//! Postup: e^x = 2^z, z = x / ln 2 = n + r (|r| ≤ ½), 2^r polynómom stupňa 5, 2^n priamo do exponentu.
//! .NET spája násobenie a sčítanie polynómu (`MultiplyAddEstimate`) tam, kde má procesor FMA –
//! aritmetika A (AVX2 + FMA) ho spája, aritmetika B (bez FMA) nie. Každá dráha vektora sa počíta
//! samostatne, takže skalárna funkcia dáva po prvkoch to isté ako vektor .NET.

const V_ARG_MAX: u32 = 0x42AE_0000;
const V_EXPF_MIN: f32 = -103.972_08;
const V_EXPF_MAX: f32 = 88.722_84;
const V_EXPF_HUGE: f64 = 6_755_399_441_055_744.0;
// 1/ln 2 (= LOG2_E) presne tak, ako je zapísané v .NET
#[allow(clippy::approx_constant)]
const V_TBL_LN2: f64 = 1.442_695_040_888_963_4;
const C1: f64 = 1.000_000_075_489_570_4;
const C2: f64 = 0.693_147_225_408_758_5;
const C3: f64 = 0.240_221_073_743_221_9;
const C4: f64 = 0.055_502_972_977_025_39;
const C5: f64 = 0.009_676_036_358_193_323;
const C6: f64 = 0.001_341_000_536_524_434;

/// e^x ako .NET na procesore s FMA (aritmetika A). Na x86-64 bez zapnutého FMA ide `mul_add` cez
/// softvér – výsledok je rovnaký, len pomalší; rýchle cesty túto funkciu volajú z funkcií s FMA.
#[inline(always)]
pub(crate) fn exp_a(x: f32) -> f32 {
    let (n, r) = redukcia(x);
    let r2 = r * r;
    let r4 = r2 * r2;
    let poly = r4.mul_add(
        C6.mul_add(r, C5),
        r2.mul_add(C4.mul_add(r, C3), C2.mul_add(r, C1)),
    );
    hranice(x, zloz(poly, n))
}

/// e^x ako .NET bez FMA (aritmetika B): násobenie a sčítanie zaokrúhlené zvlášť.
#[inline(always)]
pub(crate) fn exp_b(x: f32) -> f32 {
    let (n, r) = redukcia(x);
    let r2 = r * r;
    let r4 = r2 * r2;
    let poly = r4 * (C6 * r + C5) + (r2 * (C4 * r + C3) + (C2 * r + C1));
    hranice(x, zloz(poly, n))
}

/// z = x / ln 2, n = celá časť (v bitoch čísla z + 1,5·2^52), r = z − n.
#[inline(always)]
fn redukcia(x: f32) -> (u64, f64) {
    let z = f64::from(x) * V_TBL_LN2;
    let dn = z + V_EXPF_HUGE;
    let n = dn.to_bits();
    let r = z - (dn - V_EXPF_HUGE);
    (n, r)
}

/// 2^n · poly: n pripočítané priamo k exponentu double, potom zaokrúhlenie na float.
#[inline(always)]
fn zloz(poly: f64, n: u64) -> f32 {
    f64::from_bits(poly.to_bits().wrapping_add(n << 52)) as f32
}

/// Mimo −103 < x < 88: nekonečno nad hornou hranicou, nula pod dolnou (NaN ostáva NaN).
#[inline(always)]
fn hranice(x: f32, mut v: f32) -> f32 {
    if x.abs().to_bits() > V_ARG_MAX {
        if x > V_EXPF_MAX {
            v = f32::INFINITY;
        }
        if x < V_EXPF_MIN {
            v = 0.0;
        }
    }
    v
}
