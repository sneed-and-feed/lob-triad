//! Isolated Quad-SIMD leaf kernels (`AVX2+FMA`, `SSE2`, `AArch64 NEON`, `WASM32 SIMD128`,
//! and scalar fallback) for `lob_triad_rs`.
//!
//! Every entry point accepts safe Rust values or fixed-size array references so that
//! [`crate::safe_core`] (`#![forbid(unsafe_code)]`) can call hardware-accelerated leaf
//! operations without containing any `unsafe` code.

use crate::MAX_CHANNELS;

/// Hardware-accelerated `f32` square root with scalar fallback (exact IEEE-754 `< 1 ULP`).
#[inline(always)]
pub fn fast_sqrt(x: f32) -> f32 {
    if x.is_nan() {
        return f32::NAN;
    }
    if x <= 0.0 {
        return 0.0;
    }
    if !x.is_finite() {
        return x;
    }
    #[cfg(all(not(kani), target_arch = "x86_64"))]
    unsafe {
        use core::arch::x86_64::*;
        _mm_cvtss_f32(_mm_sqrt_ss(_mm_set_ss(x)))
    }
    #[cfg(all(not(kani), target_arch = "aarch64"))]
    unsafe {
        use core::arch::aarch64::*;
        vgetq_lane_f32::<0>(vsqrtq_f32(vdupq_n_f32(x)))
    }
    #[cfg(all(not(kani), target_arch = "wasm32", target_feature = "simd128"))]
    {
        use core::arch::wasm32::*;
        f32x4_extract_lane::<0>(f32x4_sqrt(f32x4_splat(x)))
    }
    #[cfg(any(
        kani,
        not(any(
            target_arch = "x86_64",
            target_arch = "aarch64",
            all(target_arch = "wasm32", target_feature = "simd128")
        ))
    ))]
    {
        crate::safe_core::fast_sqrt_scalar_f32(x)
    }
}

/// Hardware-accelerated `f64` square root with scalar fallback (exact IEEE-754 `< 1 ULP`).
#[inline(always)]
pub fn fast_sqrt_f64(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x <= 0.0 {
        return 0.0;
    }
    if !x.is_finite() {
        return x;
    }
    #[cfg(all(not(kani), target_arch = "x86_64"))]
    unsafe {
        use core::arch::x86_64::*;
        _mm_cvtsd_f64(_mm_sqrt_sd(_mm_setzero_pd(), _mm_set_sd(x)))
    }
    #[cfg(all(not(kani), target_arch = "aarch64"))]
    unsafe {
        use core::arch::aarch64::*;
        vgetq_lane_f64::<0>(vsqrtq_f64(vdupq_n_f64(x)))
    }
    #[cfg(all(not(kani), target_arch = "wasm32", target_feature = "simd128"))]
    {
        use core::arch::wasm32::*;
        f64x2_extract_lane::<0>(f64x2_sqrt(f64x2_splat(x)))
    }
    #[cfg(any(
        kani,
        not(any(
            target_arch = "x86_64",
            target_arch = "aarch64",
            all(target_arch = "wasm32", target_feature = "simd128")
        ))
    ))]
    {
        crate::safe_core::fast_sqrt_scalar_f64(x)
    }
}

/// Quad-SIMD 8-lane dot product for `MAX_CHANNELS = 8` venue vectors
/// (`AVX2+FMA` / `SSE2` / `NEON` / `WASM128` / scalar).
#[inline(always)]
pub fn dot8_f32_simd(a: &[f32; MAX_CHANNELS], b: &[f32; MAX_CHANNELS]) -> f32 {
    #[cfg(all(
        not(any(miri, kani)),
        target_arch = "x86_64",
        target_feature = "avx2",
        target_feature = "fma"
    ))]
    unsafe {
        use core::arch::x86_64::*;
        let va = _mm256_loadu_ps(a.as_ptr());
        let vb = _mm256_loadu_ps(b.as_ptr());
        let prod = _mm256_mul_ps(va, vb);
        let lo = _mm256_castps256_ps128(prod);
        let hi = _mm256_extractf128_ps::<1>(prod);
        let sum4 = _mm_add_ps(lo, hi);
        let shuf = _mm_movehdup_ps(sum4);
        let sum2 = _mm_add_ps(sum4, shuf);
        let shuf2 = _mm_movehl_ps(shuf, sum2);
        _mm_cvtss_f32(_mm_add_ss(sum2, shuf2))
    }
    #[cfg(all(
        not(any(miri, kani)),
        target_arch = "x86_64",
        not(all(target_feature = "avx2", target_feature = "fma"))
    ))]
    unsafe {
        use core::arch::x86_64::*;
        let a0 = _mm_loadu_ps(a.as_ptr());
        let b0 = _mm_loadu_ps(b.as_ptr());
        let a1 = _mm_loadu_ps(a.as_ptr().add(4));
        let b1 = _mm_loadu_ps(b.as_ptr().add(4));
        let sum4 = _mm_add_ps(_mm_mul_ps(a0, b0), _mm_mul_ps(a1, b1));
        let hi = _mm_movehl_ps(sum4, sum4);
        let sum2 = _mm_add_ps(sum4, hi);
        let shuf = _mm_shuffle_ps::<0x55>(sum2, sum2);
        _mm_cvtss_f32(_mm_add_ss(sum2, shuf))
    }
    #[cfg(all(not(any(miri, kani)), target_arch = "aarch64"))]
    unsafe {
        use core::arch::aarch64::*;
        let a0 = vld1q_f32(a.as_ptr());
        let b0 = vld1q_f32(b.as_ptr());
        let a1 = vld1q_f32(a.as_ptr().add(4));
        let b1 = vld1q_f32(b.as_ptr().add(4));
        let acc = vfmaq_f32(vmulq_f32(a0, b0), a1, b1);
        vaddvq_f32(acc)
    }
    #[cfg(all(not(any(miri, kani)), target_arch = "wasm32", target_feature = "simd128"))]
    unsafe {
        use core::arch::wasm32::*;
        let a0 = v128_load(a.as_ptr() as *const v128);
        let b0 = v128_load(b.as_ptr() as *const v128);
        let a1 = v128_load(a.as_ptr().add(4) as *const v128);
        let b1 = v128_load(b.as_ptr().add(4) as *const v128);
        let sum4 = f32x4_add(f32x4_mul(a0, b0), f32x4_mul(a1, b1));
        f32x4_extract_lane::<0>(sum4)
            + f32x4_extract_lane::<1>(sum4)
            + f32x4_extract_lane::<2>(sum4)
            + f32x4_extract_lane::<3>(sum4)
    }
    #[cfg(any(
        miri,
        kani,
        not(any(
            target_arch = "x86_64",
            target_arch = "aarch64",
            all(target_arch = "wasm32", target_feature = "simd128")
        ))
    ))]
    {
        let mut s = 0.0f32;
        for i in 0..MAX_CHANNELS {
            s += a[i] * b[i];
        }
        s
    }
}
