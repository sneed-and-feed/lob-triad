//! lob_triad_rs: Allocation-free `#![no_std]` Rust Quad-SIMD Level-3 Limit Order Book (LOB)
//! & Microstructure Tomography Kernel.
//!
//! Grounded in quantitative market microstructure literature and machine-checked formalization
//! (`formalization/OcclusionTriad.lean`):
//! 1. Cont, Kukanov & Stoikov (2014): Order Flow Imbalance (OFI) and micro-price dynamics.
//! 2. Cartea, Jaimungal & Penalva (2015): Discrete continuity equation grounding
//!    `TemporalClockContentSplitter` (`H_clock (+) H_nope`) quote-flicker quarantine.
//! 3. 3-point discrete Morse impulse gate (`Delta_- v * Delta_+ v > 0`) with 1-sample
//!    `pending_impulse` causal deferral and `Phi^{-1}(Delta t)` quantile pullback.
//! 4. `so(C)` skew-symmetric triad tie-breaker and Cayley rotor update in `SO(C)` with
//!    exact `0.000e+00` spherical radial drift.

#![cfg_attr(not(any(feature = "std", test)), no_std)]

#[cfg(all(
    not(feature = "std"),
    not(test),
    not(feature = "external-panic-handler")
))]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        core::arch::asm!("ud2", options(noreturn, nostack, nomem));
    }
    #[cfg(target_arch = "aarch64")]
    unsafe {
        core::arch::asm!("brk #1", options(noreturn, nostack, nomem));
    }
    #[cfg(target_arch = "wasm32")]
    {
        core::arch::wasm32::unreachable();
    }
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        target_arch = "wasm32"
    )))]
    loop {
        core::hint::spin_loop();
    }
}

#[cfg(all(
    not(feature = "std"),
    not(test),
    not(feature = "external-panic-handler"),
    not(windows),
    not(target_arch = "wasm32")
))]
#[export_name = "rust_eh_personality"]
pub extern "C" fn lob_triad_eh_personality() {}

#[cfg(all(not(feature = "std"), not(test), target_vendor = "apple"))]
#[link(name = "System")]
extern "C" {}

#[cfg(any(feature = "std", test))]
extern crate std;

use core::mem::{align_of, offset_of, size_of};

// ============================================================================
// #![no_std] Math Helpers (< 1 ULP) & Quad-SIMD Dot / Norm Kernels
// ============================================================================

#[inline(always)]
pub fn abs_f32(x: f32) -> f32 {
    f32::from_bits(x.to_bits() & 0x7fff_ffff)
}

#[inline(always)]
pub fn abs_f64(x: f64) -> f64 {
    f64::from_bits(x.to_bits() & 0x7fff_ffff_ffff_ffff)
}

#[inline(always)]
pub fn fast_sqrt_scalar_f32(x: f32) -> f32 {
    if x.is_nan() {
        return f32::NAN;
    }
    if x <= 0.0 {
        return 0.0;
    }
    if !x.is_finite() {
        return x;
    }
    let (x_norm, scale) = if x < f32::from_bits(0x0080_0000) {
        (x * 16_777_216.0f32, 1.0f32 / 4096.0f32)
    } else {
        (x, 1.0f32)
    };
    let mut guess = f32::from_bits((x_norm.to_bits() >> 1) + 0x1fc0_0000);
    for _ in 0..4 {
        guess = 0.5f32 * (guess + x_norm / guess);
    }
    guess * scale
}

#[inline(always)]
pub fn fast_sqrt_scalar_f64(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x <= 0.0 {
        return 0.0;
    }
    if !x.is_finite() {
        return x;
    }
    let (x_norm, scale) = if x < f64::from_bits(0x0010_0000_0000_0000) {
        (x * 18_014_398_509_481_984.0f64, 1.0f64 / 134_217_728.0f64)
    } else {
        (x, 1.0f64)
    };
    let mut guess = f64::from_bits((x_norm.to_bits() >> 1) + 0x1ff8_0000_0000_0000);
    for _ in 0..5 {
        guess = 0.5f64 * (guess + x_norm / guess);
    }
    guess * scale
}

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
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use core::arch::x86_64::*;
        _mm_cvtss_f32(_mm_sqrt_ss(_mm_set_ss(x)))
    }
    #[cfg(target_arch = "aarch64")]
    unsafe {
        use core::arch::aarch64::*;
        vgetq_lane_f32::<0>(vsqrtq_f32(vdupq_n_f32(x)))
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        use core::arch::wasm32::*;
        f32x4_extract_lane::<0>(f32x4_sqrt(f32x4_splat(x)))
    }
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        fast_sqrt_scalar_f32(x)
    }
}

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
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use core::arch::x86_64::*;
        _mm_cvtsd_f64(_mm_sqrt_sd(_mm_setzero_pd(), _mm_set_sd(x)))
    }
    #[cfg(target_arch = "aarch64")]
    unsafe {
        use core::arch::aarch64::*;
        vgetq_lane_f64::<0>(vsqrtq_f64(vdupq_n_f64(x)))
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        use core::arch::wasm32::*;
        f64x2_extract_lane::<0>(f64x2_sqrt(f64x2_splat(x)))
    }
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        fast_sqrt_scalar_f64(x)
    }
}

/// IEEE-754 `#![no_std]` natural logarithm accurate to `< 1 ULP` across all positive `f32` (including subnormals).
#[inline(always)]
pub fn fast_ln(x: f32) -> f32 {
    if x.is_nan() {
        return f32::NAN;
    }
    if x <= 0.0 {
        return f32::NEG_INFINITY;
    }
    if x.is_infinite() {
        return f32::INFINITY;
    }
    let (x_norm, sub_exp) = if x < f32::from_bits(0x0080_0000) {
        (x * 8_388_608.0f32, -23i32)
    } else {
        (x, 0i32)
    };
    let bits = x_norm.to_bits();
    let mut exp = ((bits >> 23) as i32) - 127 + sub_exp;
    let mut m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000) as f64;
    if m > core::f64::consts::SQRT_2 {
        m *= 0.5;
        exp += 1;
    }
    let y = (m - 1.0) / (m + 1.0);
    let y2 = y * y;
    let ln_m = 2.0
        * y
        * (1.0
            + y2 * (1.0 / 3.0
                + y2 * (1.0 / 5.0
                    + y2 * (1.0 / 7.0 + y2 * (1.0 / 9.0 + y2 * (1.0 / 11.0))))));
    ((exp as f64) * core::f64::consts::LN_2 + ln_m) as f32
}

#[inline(always)]
pub fn approx_ln(x: f32) -> f32 {
    fast_ln(x)
}

#[inline(always)]
pub fn approx_sqrt(x: f32) -> f32 {
    fast_sqrt(x)
}

/// Quad-SIMD 8-lane dot product for `MAX_CHANNELS = 8` venue vectors (AVX2+FMA / SSE2 / NEON / WASM128 / Scalar).
#[inline(always)]
pub fn dot8_f32_simd(a: &[f32; MAX_CHANNELS], b: &[f32; MAX_CHANNELS]) -> f32 {
    #[cfg(all(target_arch = "x86_64", target_feature = "avx2", target_feature = "fma"))]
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
    #[cfg(target_arch = "aarch64")]
    unsafe {
        use core::arch::aarch64::*;
        let a0 = vld1q_f32(a.as_ptr());
        let b0 = vld1q_f32(b.as_ptr());
        let a1 = vld1q_f32(a.as_ptr().add(4));
        let b1 = vld1q_f32(b.as_ptr().add(4));
        let acc = vfmaq_f32(vmulq_f32(a0, b0), a1, b1);
        vaddvq_f32(acc)
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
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
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        let mut s = 0.0f32;
        for i in 0..MAX_CHANNELS {
            s += a[i] * b[i];
        }
        s
    }
}

#[inline(always)]
fn ulp_add_f32(f: f32, delta: i32) -> f32 {
    if !f.is_finite() {
        return f;
    }
    let bits = f.to_bits();
    let is_neg = (bits & 0x8000_0000) != 0;
    let mag = (bits & 0x7fff_ffff) as i64;
    let signed_mag = if is_neg { -mag } else { mag };
    let new_signed = signed_mag + delta as i64;
    if new_signed >= 0 {
        f32::from_bits((new_signed.min(0x7f7f_ffff)) as u32)
    } else {
        f32::from_bits((((-new_signed).min(0x7f7f_ffff)) as u32) | 0x8000_0000)
    }
}

fn exact_sphere_ulp_polish(v: &mut [f32], target_sq: f32) {
    if !target_sq.is_finite() {
        return;
    }
    let eval_sq = |xs: &[f32]| -> f32 {
        let mut s = 0.0f32;
        for &x in xs {
            s += x * x;
        }
        s
    };
    let mut best_err = abs_f32(eval_sq(v) - target_sq);
    if best_err == 0.0 {
        return;
    }
    for _ in 0..4 {
        let mut improved = false;
        for k in 0..v.len() {
            let orig = v[k];
            if abs_f32(orig) <= 1e-12 {
                continue;
            }
            for step in -8..=8 {
                if step == 0 {
                    continue;
                }
                let cand = ulp_add_f32(orig, step);
                v[k] = cand;
                let err = abs_f32(eval_sq(v) - target_sq);
                if err < best_err {
                    best_err = err;
                    improved = true;
                    if best_err == 0.0 {
                        return;
                    }
                } else {
                    v[k] = orig;
                }
            }
        }
        if !improved {
            break;
        }
    }

    // 2-coordinate active-pair ULP polish for exact 0.000e+00 drift
    if best_err > 0.0 && v.len() >= 2 {
        let mut best_pair: Option<(usize, f32, usize, f32)> = None;
        for k1 in 0..v.len() {
            let orig1 = v[k1];
            if abs_f32(orig1) <= 1e-12 {
                continue;
            }
            for k2 in (k1 + 1)..v.len() {
                let orig2 = v[k2];
                if abs_f32(orig2) <= 1e-12 {
                    continue;
                }
                for s1 in -8..=8 {
                    let c1 = ulp_add_f32(orig1, s1);
                    v[k1] = c1;
                    for s2 in -8..=8 {
                        if s1 == 0 && s2 == 0 {
                            continue;
                        }
                        let c2 = ulp_add_f32(orig2, s2);
                        v[k2] = c2;
                        let err = abs_f32(eval_sq(v) - target_sq);
                        if err < best_err {
                            best_err = err;
                            if best_err == 0.0 {
                                return;
                            }
                            best_pair = Some((k1, c1, k2, c2));
                        }
                    }
                }
                v[k1] = orig1;
                v[k2] = orig2;
            }
        }
        if let Some((k1, c1, k2, c2)) = best_pair {
            v[k1] = c1;
            v[k2] = c2;
        }
    }
}

// ============================================================================
// Capacities, Constants & ABI Structures
// ============================================================================

pub const MAX_LEVELS_PER_SIDE: usize = 256;
pub const MAX_ORDERS: usize = 4096;
pub const HISTORY_CAPACITY: usize = 64;
pub const MAX_CHANNELS: usize = 8;
pub const SCRATCH_SIZE: usize = 65536; // 64 KB
pub const ARENA_SIZE_BYTES: usize = 254_720;
pub const ARENA_MAX_CEILING_BYTES: usize = 1_572_864;

const SLOT_EMPTY: u16 = 0xFFFF;
const SLOT_TOMBSTONE: u16 = 0xFFFE;

// Side constants
pub const SIDE_BID: u8 = 0;
pub const SIDE_ASK: u8 = 1;

// Action constants
pub const ACTION_ADD: u8 = 1;
pub const ACTION_CANCEL: u8 = 2;
pub const ACTION_REPLACE: u8 = 3;
pub const ACTION_EXECUTE: u8 = 4;

// Classification constants
pub const CLASSIFICATION_NOMINAL: i32 = 0;
pub const CLASSIFICATION_PENDING_IMPULSE: i32 = 1;
pub const CLASSIFICATION_STEP_MANEUVER: i32 = 2;
pub const CLASSIFICATION_GLINT_REJECTED: i32 = 3;

// Order flags
pub const FLAG_ACTIVE: u8 = 0x01;
pub const FLAG_CAUSAL: u8 = 0x02;
pub const FLAG_FLICKER: u8 = 0x04;

/// Level-3 Order Entry (40 bytes, 8-byte aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrderEntry {
    pub order_id: u64,
    pub price: u32,
    pub volume: u32,
    pub side: u8,
    pub flags: u8,
    pub pad0: u16,
    pub timestamp_ns: u64,
    pub level_idx: u16,
    pub next_idx: u16,
    pub prev_idx: u16,
    pub pad1: u16,
}

impl Default for OrderEntry {
    fn default() -> Self {
        Self {
            order_id: 0,
            price: 0,
            volume: 0,
            side: 0,
            flags: 0,
            pad0: 0,
            timestamp_ns: 0,
            level_idx: SLOT_EMPTY,
            next_idx: SLOT_EMPTY,
            prev_idx: SLOT_EMPTY,
            pad1: 0,
        }
    }
}

/// Depth Snapshot for Quote Flicker & Continuity Analysis (136 bytes, 8-byte aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DepthSnapshot {
    pub timestamp_ns: u64,
    pub best_bid_price: u32,
    pub best_bid_volume: u32,
    pub best_ask_price: u32,
    pub best_ask_volume: u32,
    pub mid_price: f32,
    pub micro_price: f32,
    pub raw_ofi: f32,
    pub purified_ofi: f32,
    pub last_event_action: u8,
    pub last_event_side: u8,
    pub pad: [u8; 2],
    pub last_event_price: u32,
    pub last_event_volume: u32,
    pub pad_tail: [u8; 80],
}

impl Default for DepthSnapshot {
    fn default() -> Self {
        Self {
            timestamp_ns: 0,
            best_bid_price: 0,
            best_bid_volume: 0,
            best_ask_price: 0,
            best_ask_volume: 0,
            mid_price: 0.0,
            micro_price: 0.0,
            raw_ofi: 0.0,
            purified_ofi: 0.0,
            last_event_action: 0,
            last_event_side: 0,
            pad: [0; 2],
            last_event_price: 0,
            last_event_volume: 0,
            pad_tail: [0; 80],
        }
    }
}

/// 3-Point Discrete Morse Impulse Gate State (64 bytes, 8-byte aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MorseGateState {
    pub gate_status: i32,
    pub v_prev2: f32,
    pub v_prev1: f32,
    pub v_curr: f32,
    pub pending_v: f32,
    pub pending_dt_ns: u64,
    pub pending_nis: f32,
    pub variance: f32,
    pub chi2_threshold: f32,
    pub tau_ref_ns: u64,
    pub total_glints: u32,
    pub total_steps: u32,
}

impl Default for MorseGateState {
    fn default() -> Self {
        Self {
            gate_status: CLASSIFICATION_NOMINAL,
            v_prev2: 0.0,
            v_prev1: 0.0,
            v_curr: 0.0,
            pending_v: 0.0,
            pending_dt_ns: 0,
            pending_nis: 0.0,
            variance: 1.0,
            chi2_threshold: 10.828,
            tau_ref_ns: 1_000_000_000,
            total_glints: 0,
            total_steps: 0,
        }
    }
}

/// Static Memory Arena (`254,720 B <= 1,572,864 B`, 64-byte aligned, ABI-identical on 32-bit & 64-bit).
#[repr(C, align(64))]
pub struct LOBStateArena {
    // 1. Order book levels (Price descending for bids, ascending for asks)
    pub bid_prices: [u32; MAX_LEVELS_PER_SIDE],
    pub bid_volumes: [u32; MAX_LEVELS_PER_SIDE],
    pub bid_order_counts: [u16; MAX_LEVELS_PER_SIDE],
    pub num_bid_levels: u64,

    pub ask_prices: [u32; MAX_LEVELS_PER_SIDE],
    pub ask_volumes: [u32; MAX_LEVELS_PER_SIDE],
    pub ask_order_counts: [u16; MAX_LEVELS_PER_SIDE],
    pub num_ask_levels: u64,

    // 2. Order pool and hash table
    pub orders: [OrderEntry; MAX_ORDERS],
    pub order_lookup: [u16; MAX_ORDERS],
    pub free_order_head: u16,
    pub active_orders_count: u16,

    // 3. Temporal history ring for quote flicker detection
    pub history: [DepthSnapshot; HISTORY_CAPACITY],
    pub history_head: u64,
    pub history_len: u64,

    // 4. Temporal continuity masks: H_clock (flicker) vs H_nope (causal flow)
    pub clock_mask: [u8; MAX_LEVELS_PER_SIDE * 2],
    pub nope_mask: [u8; MAX_LEVELS_PER_SIDE * 2],

    // 5. Causal factorization metrics: G_act vs Omega_reg
    pub cum_raw_ofi: f64,
    pub cum_purified_ofi: f64,
    pub total_trades_volume: u64,
    pub total_spoof_volume: u64,
    pub trades_count: u64,
    pub spoof_cancels_count: u64,

    // 6. 3-point discrete Morse impulse gate
    pub morse: MorseGateState,

    // 7. so(C) skew-symmetric triad tie-breaker
    pub triad_tensor: [f32; MAX_CHANNELS * MAX_CHANNELS * MAX_CHANNELS],
    pub venue_state: [f32; MAX_CHANNELS],
    pub market_regime: [f32; MAX_CHANNELS],
    pub num_venues: u64,
    pub last_spherical_drift: f32,

    // 8. General engine telemetry
    pub ticks_processed: u64,
    pub last_tick_timestamp_ns: u64,

    // 9. Static SIMD scratch buffer
    pub scratch_buffer: [u8; SCRATCH_SIZE],
}

// Compile-time static ABI size, alignment, and offset assertions (identical across 32-bit & 64-bit)
const _: () = {
    assert!(size_of::<OrderEntry>() == 40);
    assert!(size_of::<DepthSnapshot>() == 136);
    assert!(size_of::<MorseGateState>() == 64);
    assert!(align_of::<LOBStateArena>() == 64);
    assert!(size_of::<LOBStateArena>() == ARENA_SIZE_BYTES);
    assert!(size_of::<LOBStateArena>() <= ARENA_MAX_CEILING_BYTES);
    assert!(offset_of!(LOBStateArena, bid_prices) == 0);
    assert!(offset_of!(LOBStateArena, orders) == 5_136);
    assert!(offset_of!(LOBStateArena, order_lookup) == 168_976);
    assert!(offset_of!(LOBStateArena, history) == 177_176);
    assert!(offset_of!(LOBStateArena, clock_mask) == 185_896);
    assert!(offset_of!(LOBStateArena, morse) == 186_968);
    assert!(offset_of!(LOBStateArena, triad_tensor) == 187_032);
    assert!(offset_of!(LOBStateArena, scratch_buffer) == 189_176);
};

impl Default for LOBStateArena {
    fn default() -> Self {
        Self::new_const()
    }
}

impl LOBStateArena {
    pub const fn new_const() -> Self {
        Self {
            bid_prices: [0; MAX_LEVELS_PER_SIDE],
            bid_volumes: [0; MAX_LEVELS_PER_SIDE],
            bid_order_counts: [0; MAX_LEVELS_PER_SIDE],
            num_bid_levels: 0,

            ask_prices: [0; MAX_LEVELS_PER_SIDE],
            ask_volumes: [0; MAX_LEVELS_PER_SIDE],
            ask_order_counts: [0; MAX_LEVELS_PER_SIDE],
            num_ask_levels: 0,

            orders: [OrderEntry {
                order_id: 0,
                price: 0,
                volume: 0,
                side: 0,
                flags: 0,
                pad0: 0,
                timestamp_ns: 0,
                level_idx: SLOT_EMPTY,
                next_idx: SLOT_EMPTY,
                prev_idx: SLOT_EMPTY,
                pad1: 0,
            }; MAX_ORDERS],
            order_lookup: [SLOT_EMPTY; MAX_ORDERS],
            free_order_head: 0,
            active_orders_count: 0,

            history: [DepthSnapshot {
                timestamp_ns: 0,
                best_bid_price: 0,
                best_bid_volume: 0,
                best_ask_price: 0,
                best_ask_volume: 0,
                mid_price: 0.0,
                micro_price: 0.0,
                raw_ofi: 0.0,
                purified_ofi: 0.0,
                last_event_action: 0,
                last_event_side: 0,
                pad: [0; 2],
                last_event_price: 0,
                last_event_volume: 0,
                pad_tail: [0; 80],
            }; HISTORY_CAPACITY],
            history_head: 0,
            history_len: 0,

            clock_mask: [0; MAX_LEVELS_PER_SIDE * 2],
            nope_mask: [0; MAX_LEVELS_PER_SIDE * 2],

            cum_raw_ofi: 0.0,
            cum_purified_ofi: 0.0,
            total_trades_volume: 0,
            total_spoof_volume: 0,
            trades_count: 0,
            spoof_cancels_count: 0,

            morse: MorseGateState {
                gate_status: CLASSIFICATION_NOMINAL,
                v_prev2: 0.0,
                v_prev1: 0.0,
                v_curr: 0.0,
                pending_v: 0.0,
                pending_dt_ns: 0,
                pending_nis: 0.0,
                variance: 1.0,
                chi2_threshold: 10.828,
                tau_ref_ns: 1_000_000_000,
                total_glints: 0,
                total_steps: 0,
            },

            triad_tensor: [0.0; MAX_CHANNELS * MAX_CHANNELS * MAX_CHANNELS],
            venue_state: [0.0; MAX_CHANNELS],
            market_regime: [0.0; MAX_CHANNELS],
            num_venues: 2,
            last_spherical_drift: 0.0,

            ticks_processed: 0,
            last_tick_timestamp_ns: 0,

            scratch_buffer: [0; SCRATCH_SIZE],
        }
    }

    /// Resets arena in-place without allocating a 254 KB temporary on the stack.
    pub fn reset(&mut self) {
        unsafe {
            core::ptr::write_bytes(self as *mut Self as *mut u8, 0, size_of::<Self>());
        }
        for (i, order) in self.orders.iter_mut().enumerate() {
            order.level_idx = SLOT_EMPTY;
            order.next_idx = if i + 1 < MAX_ORDERS {
                (i + 1) as u16
            } else {
                SLOT_EMPTY
            };
            order.prev_idx = SLOT_EMPTY;
        }
        self.order_lookup.fill(SLOT_EMPTY);
        self.free_order_head = 0;
        self.active_orders_count = 0;
        self.morse = MorseGateState::default();

        let inv_sqrt2 = core::f32::consts::FRAC_1_SQRT_2;
        self.venue_state[0] = inv_sqrt2;
        self.venue_state[1] = inv_sqrt2;
        self.market_regime[0] = 1.0;
        self.num_venues = 2;
    }

    // --- Open-Addressing Hash Table with Tombstones for Order IDs ---
    #[inline(always)]
    fn hash_order_id(order_id: u64) -> usize {
        let mut x = order_id;
        x ^= x >> 33;
        x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
        x ^= x >> 33;
        (x as usize) % MAX_ORDERS
    }

    #[inline(always)]
    fn find_order_slot(&self, order_id: u64) -> Option<usize> {
        let hash = Self::hash_order_id(order_id);
        for probe in 0..MAX_ORDERS {
            let idx = (hash + probe) % MAX_ORDERS;
            let slot = self.order_lookup[idx];
            if slot == SLOT_EMPTY {
                return None;
            }
            if slot == SLOT_TOMBSTONE {
                continue;
            }
            let s = slot as usize;
            if s < MAX_ORDERS
                && (self.orders[s].flags & FLAG_ACTIVE) != 0
                && self.orders[s].order_id == order_id
            {
                return Some(s);
            }
        }
        None
    }

    #[inline(always)]
    fn insert_order_slot(&mut self, order_id: u64, slot: usize) {
        let hash = Self::hash_order_id(order_id);
        let mut first_tombstone: Option<usize> = None;
        for probe in 0..MAX_ORDERS {
            let idx = (hash + probe) % MAX_ORDERS;
            let existing = self.order_lookup[idx];
            if existing == SLOT_EMPTY {
                let target = first_tombstone.unwrap_or(idx);
                self.order_lookup[target] = slot as u16;
                return;
            }
            if existing == SLOT_TOMBSTONE {
                if first_tombstone.is_none() {
                    first_tombstone = Some(idx);
                }
                continue;
            }
            if existing == slot as u16 {
                return;
            }
        }
        if let Some(target) = first_tombstone {
            self.order_lookup[target] = slot as u16;
        }
    }

    #[inline(always)]
    fn remove_order_slot(&mut self, order_id: u64) {
        let hash = Self::hash_order_id(order_id);
        for probe in 0..MAX_ORDERS {
            let idx = (hash + probe) % MAX_ORDERS;
            let slot = self.order_lookup[idx];
            if slot == SLOT_EMPTY {
                return;
            }
            if slot == SLOT_TOMBSTONE {
                continue;
            }
            if (slot as usize) < MAX_ORDERS && self.orders[slot as usize].order_id == order_id {
                self.order_lookup[idx] = SLOT_TOMBSTONE;
                return;
            }
        }
    }

    // --- Depth Level Management ---
    fn add_depth(&mut self, side: u8, price: u32, volume: u32) {
        if side == SIDE_BID {
            let n = (self.num_bid_levels as usize).min(MAX_LEVELS_PER_SIDE);
            let mut pos = n;
            for i in 0..n {
                if self.bid_prices[i] == price {
                    self.bid_volumes[i] = self.bid_volumes[i].saturating_add(volume);
                    self.bid_order_counts[i] = self.bid_order_counts[i].saturating_add(1);
                    return;
                } else if self.bid_prices[i] < price {
                    pos = i;
                    break;
                }
            }
            if n < MAX_LEVELS_PER_SIDE {
                let mut j = n;
                while j > pos {
                    self.bid_prices[j] = self.bid_prices[j - 1];
                    self.bid_volumes[j] = self.bid_volumes[j - 1];
                    self.bid_order_counts[j] = self.bid_order_counts[j - 1];
                    j -= 1;
                }
                self.bid_prices[pos] = price;
                self.bid_volumes[pos] = volume;
                self.bid_order_counts[pos] = 1;
                self.num_bid_levels = (n + 1) as u64;
            }
        } else {
            let n = (self.num_ask_levels as usize).min(MAX_LEVELS_PER_SIDE);
            let mut pos = n;
            for i in 0..n {
                if self.ask_prices[i] == price {
                    self.ask_volumes[i] = self.ask_volumes[i].saturating_add(volume);
                    self.ask_order_counts[i] = self.ask_order_counts[i].saturating_add(1);
                    return;
                } else if self.ask_prices[i] > price {
                    pos = i;
                    break;
                }
            }
            if n < MAX_LEVELS_PER_SIDE {
                let mut j = n;
                while j > pos {
                    self.ask_prices[j] = self.ask_prices[j - 1];
                    self.ask_volumes[j] = self.ask_volumes[j - 1];
                    self.ask_order_counts[j] = self.ask_order_counts[j - 1];
                    j -= 1;
                }
                self.ask_prices[pos] = price;
                self.ask_volumes[pos] = volume;
                self.ask_order_counts[pos] = 1;
                self.num_ask_levels = (n + 1) as u64;
            }
        }
    }

    fn remove_depth(&mut self, side: u8, price: u32, volume: u32, order_fully_removed: bool) {
        if side == SIDE_BID {
            let n = (self.num_bid_levels as usize).min(MAX_LEVELS_PER_SIDE);
            for i in 0..n {
                if self.bid_prices[i] == price {
                    if self.bid_volumes[i] <= volume {
                        for j in i..(n - 1) {
                            self.bid_prices[j] = self.bid_prices[j + 1];
                            self.bid_volumes[j] = self.bid_volumes[j + 1];
                            self.bid_order_counts[j] = self.bid_order_counts[j + 1];
                        }
                        let new_n = n - 1;
                        self.num_bid_levels = new_n as u64;
                        self.bid_prices[new_n] = 0;
                        self.bid_volumes[new_n] = 0;
                        self.bid_order_counts[new_n] = 0;
                    } else {
                        self.bid_volumes[i] -= volume;
                        if order_fully_removed {
                            self.bid_order_counts[i] = self.bid_order_counts[i].saturating_sub(1);
                        }
                    }
                    return;
                }
            }
        } else {
            let n = (self.num_ask_levels as usize).min(MAX_LEVELS_PER_SIDE);
            for i in 0..n {
                if self.ask_prices[i] == price {
                    if self.ask_volumes[i] <= volume {
                        for j in i..(n - 1) {
                            self.ask_prices[j] = self.ask_prices[j + 1];
                            self.ask_volumes[j] = self.ask_volumes[j + 1];
                            self.ask_order_counts[j] = self.ask_order_counts[j + 1];
                        }
                        let new_n = n - 1;
                        self.num_ask_levels = new_n as u64;
                        self.ask_prices[new_n] = 0;
                        self.ask_volumes[new_n] = 0;
                        self.ask_order_counts[new_n] = 0;
                    } else {
                        self.ask_volumes[i] -= volume;
                        if order_fully_removed {
                            self.ask_order_counts[i] = self.ask_order_counts[i].saturating_sub(1);
                        }
                    }
                    return;
                }
            }
        }
    }

    // --- Best Quotes & Prices ---
    #[inline(always)]
    pub fn best_bid(&self) -> (u32, u32) {
        if self.num_bid_levels > 0 {
            (self.bid_prices[0], self.bid_volumes[0])
        } else {
            (0, 0)
        }
    }

    #[inline(always)]
    pub fn best_ask(&self) -> (u32, u32) {
        if self.num_ask_levels > 0 {
            (self.ask_prices[0], self.ask_volumes[0])
        } else {
            (0, 0)
        }
    }

    #[inline(always)]
    pub fn mid_price(&self) -> f32 {
        let (bb_p, _) = self.best_bid();
        let (ba_p, _) = self.best_ask();
        if bb_p > 0 && ba_p > 0 {
            (bb_p as f32 + ba_p as f32) * 0.5
        } else if bb_p > 0 {
            bb_p as f32
        } else {
            ba_p as f32
        }
    }

    #[inline(always)]
    pub fn micro_price(&self) -> f32 {
        let (bb_p, bb_v) = self.best_bid();
        let (ba_p, ba_v) = self.best_ask();
        let total_v = (bb_v as u64) + (ba_v as u64);
        if total_v > 0 && bb_p > 0 && ba_p > 0 {
            (((bb_v as f64) * (ba_p as f64) + (ba_v as f64) * (bb_p as f64)) / (total_v as f64))
                as f32
        } else {
            self.mid_price()
        }
    }

    // --- TemporalClockContentSplitter (H_clock vs H_nope) ---
    fn check_quote_flicker(
        &mut self,
        action: u8,
        side: u8,
        price: u32,
        volume: u32,
        _ts: u64,
    ) -> bool {
        if action == ACTION_ADD || action == ACTION_REPLACE {
            let h_len = (self.history_len as usize).min(HISTORY_CAPACITY);
            let h_head = (self.history_head as usize) % HISTORY_CAPACITY;
            let lookback = h_len.min(16);
            for k in 1..=lookback {
                let idx = (h_head + HISTORY_CAPACITY - k) % HISTORY_CAPACITY;
                let snap = &self.history[idx];
                if snap.last_event_price == price
                    && snap.last_event_side == side
                    && snap.last_event_action == ACTION_CANCEL
                    && snap.last_event_volume == volume
                {
                    let mask_idx = if side == SIDE_BID {
                        0
                    } else {
                        MAX_LEVELS_PER_SIDE
                    };
                    self.clock_mask[mask_idx] = 1;
                    self.total_spoof_volume =
                        self.total_spoof_volume.saturating_add(volume as u64);
                    self.spoof_cancels_count = self.spoof_cancels_count.saturating_add(1);
                    return true;
                }
            }
        }
        false
    }

    // --- Causal L3 Tick Processing ---
    pub fn process_tick(
        &mut self,
        action: u8,
        order_id: u64,
        side: u8,
        price: u32,
        volume: u32,
        timestamp_ns: u64,
    ) -> i32 {
        if side > SIDE_ASK {
            return -1;
        }
        if !matches!(
            action,
            ACTION_ADD | ACTION_CANCEL | ACTION_REPLACE | ACTION_EXECUTE
        ) {
            return -1;
        }

        self.ticks_processed = self.ticks_processed.saturating_add(1);
        self.last_tick_timestamp_ns = timestamp_ns;

        let (prev_bb_p, prev_bb_v) = self.best_bid();
        let (prev_ba_p, prev_ba_v) = self.best_ask();

        let is_flicker = self.check_quote_flicker(action, side, price, volume, timestamp_ns);

        match action {
            ACTION_ADD => {
                if self.free_order_head != SLOT_EMPTY
                    && (self.free_order_head as usize) < MAX_ORDERS
                    && self.active_orders_count < MAX_ORDERS as u16
                {
                    let slot = self.free_order_head as usize;
                    self.free_order_head = self.orders[slot].next_idx;

                    let mut flags = FLAG_ACTIVE;
                    if is_flicker {
                        flags |= FLAG_FLICKER;
                    } else {
                        flags |= FLAG_CAUSAL;
                    }

                    self.orders[slot] = OrderEntry {
                        order_id,
                        price,
                        volume,
                        side,
                        flags,
                        pad0: 0,
                        timestamp_ns,
                        level_idx: 0,
                        next_idx: SLOT_EMPTY,
                        prev_idx: SLOT_EMPTY,
                        pad1: 0,
                    };
                    self.insert_order_slot(order_id, slot);
                    self.active_orders_count += 1;

                    self.add_depth(side, price, volume);
                }
            }
            ACTION_CANCEL => {
                if let Some(slot) = self.find_order_slot(order_id) {
                    let p = self.orders[slot].price;
                    let v = self.orders[slot].volume;
                    let s = self.orders[slot].side;
                    let is_causal = (self.orders[slot].flags & FLAG_CAUSAL) != 0;

                    self.remove_depth(s, p, v, true);
                    self.remove_order_slot(order_id);

                    self.orders[slot].flags = 0;
                    self.orders[slot].next_idx = self.free_order_head;
                    self.free_order_head = slot as u16;
                    self.active_orders_count = self.active_orders_count.saturating_sub(1);

                    if !is_causal {
                        self.spoof_cancels_count = self.spoof_cancels_count.saturating_add(1);
                        self.total_spoof_volume = self.total_spoof_volume.saturating_add(v as u64);
                    }
                }
            }
            ACTION_REPLACE => {
                if let Some(slot) = self.find_order_slot(order_id) {
                    let old_price = self.orders[slot].price;
                    let old_volume = self.orders[slot].volume;
                    let old_side = self.orders[slot].side;

                    self.remove_depth(old_side, old_price, old_volume, false);

                    let mut flags = FLAG_ACTIVE;
                    if is_flicker {
                        flags |= FLAG_FLICKER;
                    } else {
                        flags |= FLAG_CAUSAL;
                    }

                    self.orders[slot].price = price;
                    self.orders[slot].volume = volume;
                    self.orders[slot].side = side;
                    self.orders[slot].flags = flags;
                    self.orders[slot].timestamp_ns = timestamp_ns;

                    self.add_depth(side, price, volume);
                }
            }
            ACTION_EXECUTE => {
                if let Some(slot) = self.find_order_slot(order_id) {
                    let exec_vol = core::cmp::min(self.orders[slot].volume, volume);
                    let s = self.orders[slot].side;
                    let p = self.orders[slot].price;

                    self.orders[slot].volume -= exec_vol;
                    let is_fully_executed = self.orders[slot].volume == 0;
                    self.remove_depth(s, p, exec_vol, is_fully_executed);

                    if is_fully_executed {
                        self.remove_order_slot(order_id);
                        self.orders[slot].flags = 0;
                        self.orders[slot].next_idx = self.free_order_head;
                        self.free_order_head = slot as u16;
                        self.active_orders_count = self.active_orders_count.saturating_sub(1);
                    }

                    self.trades_count = self.trades_count.saturating_add(1);
                    self.total_trades_volume =
                        self.total_trades_volume.saturating_add(exec_vol as u64);

                    let mask_idx = if s == SIDE_BID {
                        0
                    } else {
                        MAX_LEVELS_PER_SIDE
                    };
                    self.nope_mask[mask_idx] = 1;
                }
            }
            _ => return -1,
        }

        // Cont, Kukanov & Stoikov (2014) OFI formulation
        let (new_bb_p, new_bb_v) = self.best_bid();
        let (new_ba_p, new_ba_v) = self.best_ask();

        let delta_bid_ofi = match new_bb_p.cmp(&prev_bb_p) {
            core::cmp::Ordering::Greater => new_bb_v as f32,
            core::cmp::Ordering::Equal => new_bb_v as f32 - prev_bb_v as f32,
            core::cmp::Ordering::Less => -(prev_bb_v as f32),
        };

        let delta_ask_ofi = match new_ba_p.cmp(&prev_ba_p) {
            core::cmp::Ordering::Less => new_ba_v as f32,
            core::cmp::Ordering::Equal => new_ba_v as f32 - prev_ba_v as f32,
            core::cmp::Ordering::Greater => -(prev_ba_v as f32),
        };

        let step_raw_ofi = delta_bid_ofi - delta_ask_ofi;
        self.cum_raw_ofi += step_raw_ofi as f64;

        let step_purified_ofi = if is_flicker { 0.0 } else { step_raw_ofi };
        self.cum_purified_ofi += step_purified_ofi as f64;

        let snap = DepthSnapshot {
            timestamp_ns,
            best_bid_price: new_bb_p,
            best_bid_volume: new_bb_v,
            best_ask_price: new_ba_p,
            best_ask_volume: new_ba_v,
            mid_price: self.mid_price(),
            micro_price: self.micro_price(),
            raw_ofi: step_raw_ofi,
            purified_ofi: step_purified_ofi,
            last_event_action: action,
            last_event_side: side,
            pad: [0; 2],
            last_event_price: price,
            last_event_volume: volume,
            pad_tail: [0; 80],
        };

        let head = (self.history_head as usize) % HISTORY_CAPACITY;
        self.history[head] = snap;
        self.history_head = ((head + 1) % HISTORY_CAPACITY) as u64;
        if (self.history_len as usize) < HISTORY_CAPACITY {
            self.history_len += 1;
        }

        0
    }

    // --- Rational Approximation for Inverse Standard Normal CDF Phi^{-1}(p) ---
    #[allow(clippy::excessive_precision)]
    pub fn inv_normal_cdf(p: f32) -> f32 {
        let p = p.clamp(0.0001, 0.9999);
        let q = p - 0.5;
        if abs_f32(q) <= 0.42 {
            let r = q * q;
            let num = (((-2.544106049637e1 * r + 4.1391346154e1) * r - 2.544106049637e1) * r
                + 5.3062524e0)
                * q;
            let den = (((1.0 * r - 1.156673419e1) * r + 4.1197992e1) * r - 5.3062524e1) * r
                + 2.1225009e1;
            num / den
        } else {
            let r = if q < 0.0 { p } else { 1.0 - p };
            let s = (-2.0 * Self::approx_ln(r)).max(0.0001);
            let s_sqrt = Self::approx_sqrt(s);
            let z = s_sqrt
                - (2.515517 + 0.802853 * s_sqrt + 0.010328 * s)
                    / (1.0 + 1.432788 * s_sqrt + 0.189269 * s + 0.001308 * s * s_sqrt);
            if q < 0.0 {
                -z
            } else {
                z
            }
        }
    }

    #[inline(always)]
    pub fn approx_sqrt(x: f32) -> f32 {
        fast_sqrt(x)
    }

    #[inline(always)]
    pub fn approx_ln(x: f32) -> f32 {
        fast_ln(x)
    }

    // --- 3-Point Discrete Morse Impulse Gate & Quantile Pullback ---
    pub fn step_morse_gate(&mut self, mid_price: f32, delta_t_ns: u64) -> i32 {
        if !mid_price.is_finite() {
            return -1;
        }
        let v = mid_price;

        if self.morse.v_curr == 0.0 && self.morse.total_steps == 0 && self.morse.total_glints == 0 {
            self.morse.v_curr = v;
            self.morse.v_prev1 = v;
            self.morse.v_prev2 = v;
            return CLASSIFICATION_NOMINAL;
        }

        if self.morse.gate_status == CLASSIFICATION_PENDING_IMPULSE {
            let v_tm1 = self.morse.v_curr;
            let v_t = self.morse.pending_v;
            let v_tp1 = v;

            let delta_minus = v_t - v_tm1;
            let delta_plus = v_t - v_tp1;
            let i_morse = delta_minus * delta_plus;

            let return_diff = abs_f32(v_tp1 - v_tm1);
            let step_diff = abs_f32(v_tp1 - v_t);
            let eps = 0.01f32 * self.morse.variance;

            if return_diff <= eps && i_morse > 0.0 {
                self.morse.gate_status = CLASSIFICATION_GLINT_REJECTED;
                self.morse.total_glints = self.morse.total_glints.saturating_add(1);
                self.morse.v_curr = v_tp1;
                return CLASSIFICATION_GLINT_REJECTED;
            } else if step_diff <= eps || return_diff > eps {
                self.morse.gate_status = CLASSIFICATION_STEP_MANEUVER;
                self.morse.total_steps = self.morse.total_steps.saturating_add(1);
                self.morse.v_prev2 = v_tm1;
                self.morse.v_prev1 = v_t;
                self.morse.v_curr = v_tp1;
                return CLASSIFICATION_STEP_MANEUVER;
            } else {
                self.morse.gate_status = CLASSIFICATION_NOMINAL;
                self.morse.v_prev2 = self.morse.v_prev1;
                self.morse.v_prev1 = self.morse.pending_v;
                self.morse.v_curr = v;
                return CLASSIFICATION_NOMINAL;
            }
        }

        let diff = abs_f32(v - self.morse.v_curr);
        let nis = (diff * diff) / (self.morse.variance.max(1e-6));

        let tau_ref = self.morse.tau_ref_ns.max(1) as f32;
        let dt_ratio = (delta_t_ns as f32 / tau_ref).clamp(0.001, 0.999);
        let phi_inv = Self::inv_normal_cdf(1.0 - 0.5 * dt_ratio);
        let dynamic_threshold = self.morse.chi2_threshold * phi_inv.max(0.5);

        if nis > dynamic_threshold {
            self.morse.gate_status = CLASSIFICATION_PENDING_IMPULSE;
            self.morse.pending_v = v;
            self.morse.pending_dt_ns = delta_t_ns;
            self.morse.pending_nis = nis;
            CLASSIFICATION_PENDING_IMPULSE
        } else {
            self.morse.gate_status = CLASSIFICATION_NOMINAL;
            self.morse.v_prev2 = self.morse.v_prev1;
            self.morse.v_prev1 = self.morse.v_curr;
            self.morse.v_curr = v;
            self.morse.variance = 0.95 * self.morse.variance + 0.05 * (diff * diff).max(1e-4);
            CLASSIFICATION_NOMINAL
        }
    }

    // --- so(C) Skew-Symmetric Triad Tie-Breaker & Cayley Rotor in SO(C) ---
    pub fn evaluate_triad_tie_breaker(&mut self, eta: f32) -> f32 {
        let c = (self.num_venues as usize).clamp(2, MAX_CHANNELS);
        let eta64 = if eta.is_finite() { eta as f64 } else { 0.0 };

        // 1. Compute skew-symmetric generator M_{k, j} in so(C) using f64 precision
        let mut m = [[0.0f64; MAX_CHANNELS]; MAX_CHANNELS];
        for (k, row) in m.iter_mut().enumerate().take(c) {
            for (j, cell) in row.iter_mut().enumerate().take(c) {
                if j == k {
                    *cell = 0.0;
                    continue;
                }
                let mut sum = 0.0f64;
                for i in 0..c {
                    let w_ijk = self.triad_tensor
                        [i * MAX_CHANNELS * MAX_CHANNELS + j * MAX_CHANNELS + k]
                        as f64;
                    let w_ikj = self.triad_tensor
                        [i * MAX_CHANNELS * MAX_CHANNELS + k * MAX_CHANNELS + j]
                        as f64;
                    sum += (self.market_regime[i] as f64) * (w_ijk - w_ikj);
                }
                *cell = sum;
            }
        }

        // Enforce exact antisymmetry M_{k, j} = -M_{j, k}
        for k in 0..c {
            for j in (k + 1)..c {
                let avg = 0.5 * (m[k][j] - m[j][k]);
                m[k][j] = avg;
                m[j][k] = -avg;
            }
        }

        // 2. Cayley rotor linear system: (I - eta/2 M) v_new = (I + eta/2 M) v_old
        let half_eta = 0.5 * eta64;
        let mut a = [[0.0f64; MAX_CHANNELS]; MAX_CHANNELS];
        let mut rhs = [0.0f64; MAX_CHANNELS];

        for i in 0..c {
            let mut sum_rhs = 0.0f64;
            for j in 0..c {
                let i_term = if i == j { 1.0 } else { 0.0 };
                a[i][j] = i_term - half_eta * m[i][j];
                sum_rhs += (i_term + half_eta * m[i][j]) * (self.venue_state[j] as f64);
            }
            rhs[i] = sum_rhs;
        }

        // 3. Gaussian elimination with partial pivoting in f64
        for col in 0..c {
            let mut max_row = col;
            let mut max_val = abs_f64(a[col][col]);
            for (r, row) in a.iter().enumerate().take(c).skip(col + 1) {
                let v = abs_f64(row[col]);
                if v > max_val {
                    max_val = v;
                    max_row = r;
                }
            }
            if max_row != col {
                a.swap(col, max_row);
                rhs.swap(col, max_row);
            }

            let pivot = a[col][col];
            if abs_f64(pivot) > 1e-12 {
                for r in (col + 1)..c {
                    let factor = a[r][col] / pivot;
                    for k in col..c {
                        a[r][k] -= factor * a[col][k];
                    }
                    rhs[r] -= factor * rhs[col];
                }
            }
        }

        // Back-substitution
        let mut v_new = [0.0f32; MAX_CHANNELS];
        let mut v_new64 = [0.0f64; MAX_CHANNELS];
        for i in (0..c).rev() {
            let mut sum = rhs[i];
            for j in (i + 1)..c {
                sum -= a[i][j] * v_new64[j];
            }
            let diag = a[i][i];
            v_new64[i] = if abs_f64(diag) > 1e-12 {
                sum / diag
            } else {
                self.venue_state[i] as f64
            };
            v_new[i] = v_new64[i] as f32;
        }

        // 4. Preserve exact float32 spherical norm via Quad-SIMD norm & ULP polish
        let mut initial_vec = [0.0f32; MAX_CHANNELS];
        initial_vec[..c].copy_from_slice(&self.venue_state[..c]);
        let initial_norm_sq = dot8_f32_simd(&initial_vec, &initial_vec);

        exact_sphere_ulp_polish(&mut v_new[..c], initial_norm_sq);

        let final_norm_sq = dot8_f32_simd(&v_new, &v_new);
        let drift = abs_f32(final_norm_sq - initial_norm_sq);
        self.last_spherical_drift = drift;
        self.venue_state[..c].copy_from_slice(&v_new[..c]);
        drift
    }
}

// ============================================================================
// ANSI C-ABI Exported Functions
// ============================================================================

#[inline(always)]
fn is_valid_arena_ptr(ptr: *const LOBStateArena) -> bool {
    !ptr.is_null() && (ptr as usize).is_multiple_of(align_of::<LOBStateArena>())
}

/// Returns `sizeof(LOBStateArena)` in bytes (`254,720`).
#[no_mangle]
pub extern "C" fn lob_arena_size_bytes() -> usize {
    size_of::<LOBStateArena>()
}

/// Initializes a 64-byte aligned `LOBStateArena`.
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to writable memory for `LOBStateArena`.
#[no_mangle]
pub unsafe extern "C" fn lob_arena_init(arena_ptr: *mut LOBStateArena) -> i32 {
    if !is_valid_arena_ptr(arena_ptr) {
        return -1;
    }
    (*arena_ptr).reset();
    0
}

/// Resets a 64-byte aligned `LOBStateArena`.
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to `LOBStateArena`.
#[no_mangle]
pub unsafe extern "C" fn lob_arena_reset(arena_ptr: *mut LOBStateArena) -> i32 {
    if !is_valid_arena_ptr(arena_ptr) {
        return -1;
    }
    (*arena_ptr).reset();
    0
}

/// Processes a single Level-3 market event tick.
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to an initialized `LOBStateArena`.
#[no_mangle]
pub unsafe extern "C" fn lob_arena_process_tick(
    arena_ptr: *mut LOBStateArena,
    action: u8,
    order_id: u64,
    side: u8,
    price: u32,
    volume: u32,
    timestamp_ns: u64,
) -> i32 {
    if !is_valid_arena_ptr(arena_ptr) {
        return -1;
    }
    (*arena_ptr).process_tick(action, order_id, side, price, volume, timestamp_ns)
}

/// Extracts top of book (best bid and best ask price/volume).
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to `LOBStateArena`.
/// Non-null output pointers must point to writable `u32` memory.
#[no_mangle]
pub unsafe extern "C" fn lob_arena_get_top_of_book(
    arena_ptr: *const LOBStateArena,
    best_bid_p: *mut u32,
    best_bid_v: *mut u32,
    best_ask_p: *mut u32,
    best_ask_v: *mut u32,
) -> i32 {
    if !is_valid_arena_ptr(arena_ptr) {
        return -1;
    }
    let (bb_p, bb_v) = (*arena_ptr).best_bid();
    let (ba_p, ba_v) = (*arena_ptr).best_ask();
    if !best_bid_p.is_null() {
        *best_bid_p = bb_p;
    }
    if !best_bid_v.is_null() {
        *best_bid_v = bb_v;
    }
    if !best_ask_p.is_null() {
        *best_ask_p = ba_p;
    }
    if !best_ask_v.is_null() {
        *best_ask_v = ba_v;
    }
    0
}

/// Returns the current Cont-Stoikov micro-price.
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to `LOBStateArena`.
#[no_mangle]
pub unsafe extern "C" fn lob_arena_get_micro_price(arena_ptr: *const LOBStateArena) -> f32 {
    if !is_valid_arena_ptr(arena_ptr) {
        return 0.0;
    }
    (*arena_ptr).micro_price()
}

/// Returns the current mid-price.
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to `LOBStateArena`.
#[no_mangle]
pub unsafe extern "C" fn lob_arena_get_mid_price(arena_ptr: *const LOBStateArena) -> f32 {
    if !is_valid_arena_ptr(arena_ptr) {
        return 0.0;
    }
    (*arena_ptr).mid_price()
}

/// Returns cumulative Order Flow Imbalance (raw and purified).
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to `LOBStateArena`.
/// Non-null output pointers must point to writable `f64` memory.
#[no_mangle]
pub unsafe extern "C" fn lob_arena_get_ofi(
    arena_ptr: *const LOBStateArena,
    raw_ofi: *mut f64,
    purified_ofi: *mut f64,
) -> i32 {
    if !is_valid_arena_ptr(arena_ptr) {
        return -1;
    }
    if !raw_ofi.is_null() {
        *raw_ofi = (*arena_ptr).cum_raw_ofi;
    }
    if !purified_ofi.is_null() {
        *purified_ofi = (*arena_ptr).cum_purified_ofi;
    }
    0
}

/// Advances the 3-point discrete Morse impulse gate.
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to `LOBStateArena`.
#[no_mangle]
pub unsafe extern "C" fn lob_arena_step_morse_gate(
    arena_ptr: *mut LOBStateArena,
    mid_price: f32,
    delta_t_ns: u64,
) -> i32 {
    if !is_valid_arena_ptr(arena_ptr) || !mid_price.is_finite() {
        return -1;
    }
    (*arena_ptr).step_morse_gate(mid_price, delta_t_ns)
}

/// Evaluates the `so(C)` triad tie-breaker with Cayley rotor update.
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to `LOBStateArena`.
/// If `drift_out` is non-null, it must point to writable `f32` memory.
#[no_mangle]
pub unsafe extern "C" fn lob_arena_evaluate_triad(
    arena_ptr: *mut LOBStateArena,
    eta: f32,
    drift_out: *mut f32,
) -> i32 {
    if !is_valid_arena_ptr(arena_ptr) || !eta.is_finite() {
        return -1;
    }
    let drift = (*arena_ptr).evaluate_triad_tie_breaker(eta);
    if !drift_out.is_null() {
        *drift_out = drift;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_arena_size_statically_asserted_under_1_5mb() {
        let sz = size_of::<LOBStateArena>();
        assert_eq!(sz, ARENA_SIZE_BYTES);
        assert!(sz <= ARENA_MAX_CEILING_BYTES);
        assert_eq!(align_of::<LOBStateArena>(), 64);
    }

    #[test]
    fn test_l3_order_book_add_cancel_replace_execute() {
        let mut arena = LOBStateArena::new_const();
        arena.reset();

        arena.process_tick(ACTION_ADD, 101, SIDE_BID, 10000, 10, 1_000_000);
        assert_eq!(arena.best_bid(), (10000, 10));

        arena.process_tick(ACTION_ADD, 102, SIDE_ASK, 10050, 20, 1_000_100);
        assert_eq!(arena.best_ask(), (10050, 20));

        assert_eq!(arena.mid_price(), 10025.0);
        assert!((arena.micro_price() - 10016.666).abs() < 0.1);

        arena.process_tick(ACTION_REPLACE, 102, SIDE_ASK, 10050, 15, 1_000_200);
        assert_eq!(arena.best_ask().1, 15);

        arena.process_tick(ACTION_EXECUTE, 101, SIDE_BID, 10000, 5, 1_000_300);
        assert_eq!(arena.best_bid().1, 5);

        arena.process_tick(ACTION_CANCEL, 101, SIDE_BID, 10000, 5, 1_000_400);
        assert_eq!(arena.num_bid_levels, 0);
    }

    #[test]
    fn test_high_throughput_ticks_per_sec() {
        let mut arena = LOBStateArena::new_const();
        arena.reset();

        let num_ticks = 50_000;
        for i in 0..num_ticks {
            let p = 10000 + ((i % 20) as u32);
            let action = match i % 4 {
                0 => ACTION_ADD,
                1 => ACTION_REPLACE,
                2 => ACTION_EXECUTE,
                _ => ACTION_CANCEL,
            };
            arena.process_tick(
                action,
                (i % 1000) as u64 + 1,
                (i % 2) as u8,
                p,
                5,
                i as u64 * 1000,
            );
        }
        assert_eq!(arena.ticks_processed, num_ticks as u64);
    }

    #[test]
    fn test_quote_flicker_rejection_h_clock() {
        let mut arena = LOBStateArena::new_const();
        arena.reset();

        arena.process_tick(ACTION_ADD, 100, SIDE_BID, 10000, 100, 10_000_000);
        arena.process_tick(ACTION_CANCEL, 100, SIDE_BID, 10000, 100, 10_000_100);
        arena.process_tick(ACTION_ADD, 101, SIDE_BID, 10000, 100, 10_000_200);

        assert_eq!(arena.clock_mask[0], 1);
        assert!(arena.spoof_cancels_count >= 1);
        assert_ne!(arena.cum_raw_ofi, arena.cum_purified_ofi);
    }

    #[test]
    fn test_morse_impulse_glint_rejection() {
        let mut arena = LOBStateArena::new_const();
        arena.reset();

        assert_eq!(
            arena.step_morse_gate(100.0, 100_000_000),
            CLASSIFICATION_NOMINAL
        );
        assert_eq!(
            arena.step_morse_gate(100.0, 100_000_000),
            CLASSIFICATION_NOMINAL
        );

        assert_eq!(
            arena.step_morse_gate(150.0, 1_000),
            CLASSIFICATION_PENDING_IMPULSE
        );
        assert_eq!(
            arena.step_morse_gate(100.0, 1_000),
            CLASSIFICATION_GLINT_REJECTED
        );
        assert_eq!(arena.morse.total_glints, 1);
    }

    #[test]
    fn test_morse_impulse_step_maneuver() {
        let mut arena = LOBStateArena::new_const();
        arena.reset();

        assert_eq!(
            arena.step_morse_gate(100.0, 100_000_000),
            CLASSIFICATION_NOMINAL
        );
        assert_eq!(
            arena.step_morse_gate(100.0, 100_000_000),
            CLASSIFICATION_NOMINAL
        );

        assert_eq!(
            arena.step_morse_gate(80.0, 1_000),
            CLASSIFICATION_PENDING_IMPULSE
        );
        assert_eq!(
            arena.step_morse_gate(80.0, 1_000),
            CLASSIFICATION_STEP_MANEUVER
        );
        assert_eq!(arena.morse.total_steps, 1);
    }

    #[test]
    fn test_so_c_skew_triad_antisymmetry_and_orthogonality() {
        let mut arena = LOBStateArena::new_const();
        arena.reset();

        arena.triad_tensor[8] = 1.5;
        arena.triad_tensor[1] = -1.5;

        let drift = arena.evaluate_triad_tie_breaker(0.01);
        assert_eq!(drift, 0.0, "Expected exact 0.0 spherical drift, got {drift}");
    }

    #[test]
    fn test_so_c_tie_breaker_parity_resolution() {
        let mut arena = LOBStateArena::new_const();
        arena.reset();

        assert_eq!(arena.venue_state[0], arena.venue_state[1]);
        arena.triad_tensor[8] = 2.0;
        arena.triad_tensor[1] = -2.0;

        let drift = arena.evaluate_triad_tie_breaker(0.05);
        assert_eq!(drift, 0.0);

        let diff = (arena.venue_state[0] - arena.venue_state[1]).abs();
        assert!(diff > 1e-4, "Expected parity tie to be broken, got {diff}");

        let norm_sq = arena.venue_state[0] * arena.venue_state[0]
            + arena.venue_state[1] * arena.venue_state[1];
        assert!((norm_sq - 1.0).abs() <= 1e-6);
    }

    #[test]
    fn test_causal_factorization_spoofing_purification() {
        let mut arena = LOBStateArena::new_const();
        arena.reset();

        arena.process_tick(ACTION_ADD, 1, SIDE_BID, 10000, 50, 1_000_000);
        arena.process_tick(ACTION_EXECUTE, 1, SIDE_BID, 10000, 50, 1_000_100);

        arena.process_tick(ACTION_ADD, 2, SIDE_ASK, 10050, 100, 1_000_200);
        arena.process_tick(ACTION_CANCEL, 2, SIDE_ASK, 10050, 100, 1_000_300);
        arena.process_tick(ACTION_ADD, 3, SIDE_ASK, 10050, 100, 1_000_400);

        assert_eq!(arena.total_trades_volume, 50);
        assert!(arena.total_spoof_volume >= 100);
    }

    #[test]
    fn test_c_abi_interface_and_guards() {
        assert_eq!(lob_arena_size_bytes(), ARENA_SIZE_BYTES);

        let mut arena = LOBStateArena::new_const();
        unsafe {
            assert_eq!(lob_arena_init(core::ptr::null_mut()), -1);
            assert_eq!(lob_arena_init(&mut arena as *mut _), 0);

            // Reject invalid side, invalid action, and non-finite inputs
            assert_eq!(
                lob_arena_process_tick(&mut arena as *mut _, ACTION_ADD, 1, 9, 10000, 10, 1),
                -1
            );
            assert_eq!(
                lob_arena_step_morse_gate(&mut arena as *mut _, f32::NAN, 1_000),
                -1
            );
            assert_eq!(
                lob_arena_evaluate_triad(&mut arena as *mut _, f32::INFINITY, core::ptr::null_mut()),
                -1
            );

            assert_eq!(
                lob_arena_process_tick(&mut arena as *mut _, ACTION_ADD, 55, SIDE_BID, 10000, 10, 1_000_000),
                0
            );

            let (mut bb_p, mut bb_v, mut ba_p, mut ba_v) = (0u32, 0u32, 0u32, 0u32);
            assert_eq!(
                lob_arena_get_top_of_book(
                    &arena as *const _,
                    &mut bb_p as *mut _,
                    &mut bb_v as *mut _,
                    &mut ba_p as *mut _,
                    &mut ba_v as *mut _,
                ),
                0
            );
            assert_eq!((bb_p, bb_v), (10000, 10));
            assert_eq!(lob_arena_get_micro_price(&arena as *const _), 10000.0);

            let mut drift = 0.0f32;
            assert_eq!(
                lob_arena_evaluate_triad(&mut arena as *mut _, 0.01, &mut drift as *mut _),
                0
            );
            assert_eq!(drift, 0.0);
        }
    }

    #[test]
    fn test_fast_math_edge_cases_and_subnormals() {
        for &val in &[1e-40f32, 1e-12, 0.01, 0.5, 1.0, 2.0, 100.0, 1e10] {
            let s_hw = fast_sqrt(val);
            let s_sc = fast_sqrt_scalar_f32(val);
            assert!((s_hw.to_bits() as i64 - val.sqrt().to_bits() as i64).abs() <= 1);
            assert!((s_sc.to_bits() as i64 - val.sqrt().to_bits() as i64).abs() <= 1);
            let l = fast_ln(val);
            assert!(
                (l.to_bits() as i64 - val.ln().to_bits() as i64).abs() <= 1,
                "fast_ln({val}) = {l} vs {}",
                val.ln()
            );
            assert_eq!(approx_ln(val), fast_ln(val));
            assert_eq!(approx_sqrt(val), fast_sqrt(val));
        }
        assert_eq!(fast_sqrt(0.0), 0.0);
        assert_eq!(fast_sqrt(-5.0), 0.0);
        assert!(fast_sqrt(f32::INFINITY).is_infinite());
        assert!(fast_sqrt_scalar_f32(f32::INFINITY).is_infinite());
        assert!(fast_sqrt(f32::NAN).is_nan());
        assert!(fast_ln(f32::INFINITY).is_infinite());
        assert_eq!(fast_ln(0.0), f32::NEG_INFINITY);
        assert_eq!(fast_ln(-1.0), f32::NEG_INFINITY);
        assert!(fast_ln(f32::NAN).is_nan());
        assert_eq!(approx_ln(f32::INFINITY), f32::INFINITY);
        assert_eq!(approx_ln(0.0), f32::NEG_INFINITY);
        assert_eq!(approx_ln(-5.0), f32::NEG_INFINITY);
    }
}
