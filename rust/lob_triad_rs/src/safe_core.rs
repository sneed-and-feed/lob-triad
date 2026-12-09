//! Pure `#![forbid(unsafe_code)]` computational and state-machine core for `lob_triad_rs`.
//!
//! Contains all `#![no_std]` mathematical primitives, Level-3 order book state transitions,
//! `H_clock (+) H_nope` quote-flicker quarantine, Cont-Kukanov-Stoikov OFI accounting,
//! 3-point discrete Morse impulse deferral gate, and `so(C)` skew-symmetric Cayley rotor
//! tie-breaker. Zero `unsafe` blocks are permitted anywhere in this module.

#![forbid(unsafe_code)]

use crate::simd::{dot8_f32_simd, fast_sqrt};
use crate::{
    DepthSnapshot, LOBStateArena, MorseGateState, OrderEntry, ACTION_ADD, ACTION_CANCEL,
    ACTION_EXECUTE, ACTION_REPLACE, CLASSIFICATION_GLINT_REJECTED, CLASSIFICATION_NOMINAL,
    CLASSIFICATION_PENDING_IMPULSE, CLASSIFICATION_STEP_MANEUVER, FLAG_ACTIVE, FLAG_CAUSAL,
    FLAG_FLICKER, HISTORY_CAPACITY, MAX_CHANNELS, MAX_LEVELS_PER_SIDE, MAX_ORDERS, SIDE_ASK,
    SIDE_BID, SLOT_EMPTY, SLOT_TOMBSTONE,
};

// ============================================================================
// #![no_std] Scalar Math Helpers (< 1 ULP)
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

/// IEEE-754 `#![no_std]` natural logarithm accurate to `< 1 ULP` across all positive `f64` (including subnormals).
#[inline(always)]
pub fn fast_ln_f64(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x <= 0.0 {
        return f64::NEG_INFINITY;
    }
    if x.is_infinite() {
        return f64::INFINITY;
    }
    let (x_norm, sub_exp) = if x < f64::from_bits(0x0010_0000_0000_0000) {
        (x * 4_503_599_627_370_496.0f64, -52i32)
    } else {
        (x, 0i32)
    };
    let bits = x_norm.to_bits();
    let mut exp = ((bits >> 52) as i32) - 1023 + sub_exp;
    let mut m = f64::from_bits((bits & 0x000f_ffff_ffff_ffff) | 0x3ff0_0000_0000_0000);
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
                    + y2 * (1.0 / 7.0
                        + y2 * (1.0 / 9.0
                            + y2 * (1.0 / 11.0
                                + y2 * (1.0 / 13.0
                                    + y2 * (1.0 / 15.0 + y2 * (1.0 / 17.0)))))))));
    (exp as f64) * core::f64::consts::LN_2 + ln_m
}

/// Peter Acklam's rational approximation for inverse standard normal CDF `Phi^{-1}(p)` in `f64`
/// (relative accuracy `< 1.15e-9` across `(0, 1)` with smooth continuity across all branches).
#[allow(clippy::excessive_precision)]
pub fn inv_normal_cdf_f64(p: f64) -> f64 {
    if !p.is_finite() {
        return f64::NAN;
    }
    let p_clamped = p.clamp(1.0e-12, 1.0 - 1.0e-12);
    const A: [f64; 6] = [
        -3.969683028665376e+01,
        2.209460984245205e+02,
        -2.759285104469687e+02,
        1.383577518672690e+02,
        -3.066479806614716e+01,
        2.506628277459239e+00,
    ];
    const B: [f64; 5] = [
        -5.447609879822406e+01,
        1.615858368580409e+02,
        -1.556989798598866e+02,
        6.680131188771972e+01,
        -1.328068155288572e+01,
    ];
    const C: [f64; 6] = [
        -7.784894002430293e-03,
        -3.223964580411365e-01,
        -2.400758277161838e+00,
        -2.549732539343734e+00,
        4.374664141464968e+00,
        2.938163982698783e+00,
    ];
    const D: [f64; 4] = [
        7.784695709041462e-03,
        3.224671290700398e-01,
        2.445134137142996e+00,
        3.754408661907416e+00,
    ];
    const PLOW: f64 = 0.02425;
    const PHIGH: f64 = 1.0 - PLOW;

    if p_clamped < PLOW {
        let q = fast_sqrt_scalar_f64(-2.0 * fast_ln_f64(p_clamped));
        let num = ((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5];
        let den = (((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0;
        num / den
    } else if p_clamped > PHIGH {
        let q = fast_sqrt_scalar_f64(-2.0 * fast_ln_f64(1.0 - p_clamped));
        let num = ((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5];
        let den = (((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0;
        -num / den
    } else {
        let q = p_clamped - 0.5;
        let r = q * q;
        let num = (((((A[0] * r + A[1]) * r + A[2]) * r + A[3]) * r + A[4]) * r + A[5]) * q;
        let den = ((((B[0] * r + B[1]) * r + B[2]) * r + B[3]) * r + B[4]) * r + 1.0;
        num / den
    }
}

/// Peter Acklam's rational approximation for inverse standard normal CDF `Phi^{-1}(p)` in `f32`.
/// Clamped to `[0.0001, 0.9999]` matching `triad-core` and `lob_triad.gate.inv_normal_cdf`,
/// evaluated in `f64` for `< 1e-6` accuracy and smooth continuity across all `p`.
pub fn inv_normal_cdf(p: f32) -> f32 {
    let p_clamped = (p.clamp(0.0001f32, 0.9999f32)) as f64;
    inv_normal_cdf_f64(p_clamped) as f32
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

/// Polishes a slice in-place by at most a few ULPs to match `target_sq` with `0.000e+00` drift.
pub fn exact_sphere_ulp_polish(v: &mut [f32], target_sq: f32) {
    if !target_sq.is_finite() {
        return;
    }
    let eval_sq = |xs: &[f32]| -> f32 {
        if xs.len() <= MAX_CHANNELS {
            let mut buf = [0.0f32; MAX_CHANNELS];
            buf[..xs.len()].copy_from_slice(xs);
            dot8_f32_simd(&buf, &buf)
        } else {
            let mut s = 0.0f32;
            for &x in xs {
                s += x * x;
            }
            s
        }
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
// Arena Initialization & Reset (Zero Stack Spill, Zero Unsafe)
// ============================================================================

/// Populates non-zero default invariants on an already zeroed [`LOBStateArena`].
pub fn init_arena_defaults(arena: &mut LOBStateArena) {
    for (i, order) in arena.orders.iter_mut().enumerate() {
        order.level_idx = SLOT_EMPTY;
        order.next_idx = if i + 1 < MAX_ORDERS {
            (i + 1) as u16
        } else {
            SLOT_EMPTY
        };
        order.prev_idx = SLOT_EMPTY;
    }
    arena.order_lookup.fill(SLOT_EMPTY);
    arena.free_order_head = 0;
    arena.active_orders_count = 0;
    arena.morse = MorseGateState::default();

    let inv_sqrt2 = core::f32::consts::FRAC_1_SQRT_2;
    arena.venue_state[0] = inv_sqrt2;
    arena.venue_state[1] = inv_sqrt2;
    arena.market_regime[0] = 1.0;
    arena.num_venues = 2;
}

/// Resets an initialized [`LOBStateArena`] completely in place without a 254 KB stack spill.
pub fn reset_arena(arena: &mut LOBStateArena) {
    arena.bid_prices.fill(0);
    arena.bid_volumes.fill(0);
    arena.bid_order_counts.fill(0);
    arena.num_bid_levels = 0;

    arena.ask_prices.fill(0);
    arena.ask_volumes.fill(0);
    arena.ask_order_counts.fill(0);
    arena.num_ask_levels = 0;

    for order in &mut arena.orders {
        *order = OrderEntry::default();
    }
    arena.order_lookup.fill(SLOT_EMPTY);
    arena.free_order_head = 0;
    arena.active_orders_count = 0;

    for snap in &mut arena.history {
        *snap = DepthSnapshot::default();
    }
    arena.history_head = 0;
    arena.history_len = 0;

    arena.clock_mask.fill(0);
    arena.nope_mask.fill(0);

    arena.cum_raw_ofi = 0.0;
    arena.cum_purified_ofi = 0.0;
    arena.total_trades_volume = 0;
    arena.total_spoof_volume = 0;
    arena.trades_count = 0;
    arena.spoof_cancels_count = 0;

    arena.triad_tensor.fill(0.0);
    arena.venue_state.fill(0.0);
    arena.market_regime.fill(0.0);
    arena.last_spherical_drift = 0.0;

    arena.ticks_processed = 0;
    arena.last_tick_timestamp_ns = 0;

    arena.scratch_buffer.fill(0);

    init_arena_defaults(arena);
}

// ============================================================================
// Level-3 Order Book, Top-of-Book, Quote-Flicker Splitter & OFI
// ============================================================================

const ORDER_MASK: usize = MAX_ORDERS - 1;
const _: () = assert!(MAX_ORDERS.is_power_of_two());

#[inline(always)]
fn hash_order_id(order_id: u64) -> usize {
    let mut x = order_id;
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    (x as usize) & ORDER_MASK
}

#[inline(always)]
fn find_order_slot(arena: &LOBStateArena, order_id: u64) -> Option<usize> {
    let hash = hash_order_id(order_id);
    for probe in 0..MAX_ORDERS {
        let idx = (hash + probe) & ORDER_MASK;
        let slot = arena.order_lookup[idx];
        if slot == SLOT_EMPTY {
            return None;
        }
        if slot == SLOT_TOMBSTONE {
            continue;
        }
        let s = slot as usize;
        if s < MAX_ORDERS
            && (arena.orders[s].flags & FLAG_ACTIVE) != 0
            && arena.orders[s].order_id == order_id
        {
            return Some(s);
        }
    }
    None
}

/// Returns the number of linear-probing steps required to locate (or confirm absence of) `order_id`.
/// Exposed for verifying O(1) lookup stability without tombstone exhaustion.
pub fn order_lookup_probe_steps(arena: &LOBStateArena, order_id: u64) -> usize {
    let hash = hash_order_id(order_id);
    for probe in 0..MAX_ORDERS {
        let idx = (hash + probe) & ORDER_MASK;
        let slot = arena.order_lookup[idx];
        if slot == SLOT_EMPTY {
            return probe + 1;
        }
        if slot == SLOT_TOMBSTONE {
            continue;
        }
        let s = slot as usize;
        if s < MAX_ORDERS
            && (arena.orders[s].flags & FLAG_ACTIVE) != 0
            && arena.orders[s].order_id == order_id
        {
            return probe + 1;
        }
    }
    MAX_ORDERS
}

#[inline(always)]
fn insert_order_slot(arena: &mut LOBStateArena, order_id: u64, slot: usize) {
    let hash = hash_order_id(order_id);
    let mut first_tombstone: Option<usize> = None;
    for probe in 0..MAX_ORDERS {
        let idx = (hash + probe) & ORDER_MASK;
        let existing = arena.order_lookup[idx];
        if existing == SLOT_EMPTY {
            let target = first_tombstone.unwrap_or(idx);
            arena.order_lookup[target] = slot as u16;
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
        arena.order_lookup[target] = slot as u16;
    }
}

/// Zero-allocation open-addressing backward-shift deletion (Knuth Algorithm R).
/// Eliminates tombstones completely so `order_lookup[4096]` never degrades to O(4096) linear scans.
#[inline(always)]
fn remove_order_slot(arena: &mut LOBStateArena, order_id: u64) {
    let hash = hash_order_id(order_id);
    let mut found_idx: Option<usize> = None;
    for probe in 0..MAX_ORDERS {
        let idx = (hash + probe) & ORDER_MASK;
        let slot = arena.order_lookup[idx];
        if slot == SLOT_EMPTY {
            return;
        }
        if slot == SLOT_TOMBSTONE {
            continue;
        }
        let s = slot as usize;
        if s < MAX_ORDERS && arena.orders[s].order_id == order_id {
            found_idx = Some(idx);
            break;
        }
    }

    let Some(mut hole) = found_idx else {
        return;
    };

    arena.order_lookup[hole] = SLOT_EMPTY;
    let mut j = (hole + 1) & ORDER_MASK;
    for _ in 0..(2 * MAX_ORDERS) {
        let slot_j = arena.order_lookup[j];
        if slot_j == SLOT_EMPTY {
            break;
        }
        if slot_j != SLOT_TOMBSTONE && (slot_j as usize) < MAX_ORDERS {
            let home = hash_order_id(arena.orders[slot_j as usize].order_id);
            let dist_hole = hole.wrapping_sub(home) & ORDER_MASK;
            let dist_j = j.wrapping_sub(home) & ORDER_MASK;
            if dist_hole < dist_j {
                arena.order_lookup[hole] = slot_j;
                arena.order_lookup[j] = SLOT_EMPTY;
                hole = j;
            }
        }
        j = (j + 1) & ORDER_MASK;
    }
}

fn add_depth(arena: &mut LOBStateArena, side: u8, price: u32, volume: u32) {
    if side == SIDE_BID {
        let n = (arena.num_bid_levels as usize).min(MAX_LEVELS_PER_SIDE);
        let mut pos = n;
        for i in 0..n {
            if arena.bid_prices[i] == price {
                arena.bid_volumes[i] = arena.bid_volumes[i].saturating_add(volume);
                arena.bid_order_counts[i] = arena.bid_order_counts[i].saturating_add(1);
                return;
            } else if arena.bid_prices[i] < price {
                pos = i;
                break;
            }
        }
        if n < MAX_LEVELS_PER_SIDE {
            let mut j = n;
            while j > pos {
                arena.bid_prices[j] = arena.bid_prices[j - 1];
                arena.bid_volumes[j] = arena.bid_volumes[j - 1];
                arena.bid_order_counts[j] = arena.bid_order_counts[j - 1];
                j -= 1;
            }
            arena.bid_prices[pos] = price;
            arena.bid_volumes[pos] = volume;
            arena.bid_order_counts[pos] = 1;
            arena.num_bid_levels = (n + 1) as u64;
        }
    } else {
        let n = (arena.num_ask_levels as usize).min(MAX_LEVELS_PER_SIDE);
        let mut pos = n;
        for i in 0..n {
            if arena.ask_prices[i] == price {
                arena.ask_volumes[i] = arena.ask_volumes[i].saturating_add(volume);
                arena.ask_order_counts[i] = arena.ask_order_counts[i].saturating_add(1);
                return;
            } else if arena.ask_prices[i] > price {
                pos = i;
                break;
            }
        }
        if n < MAX_LEVELS_PER_SIDE {
            let mut j = n;
            while j > pos {
                arena.ask_prices[j] = arena.ask_prices[j - 1];
                arena.ask_volumes[j] = arena.ask_volumes[j - 1];
                arena.ask_order_counts[j] = arena.ask_order_counts[j - 1];
                j -= 1;
            }
            arena.ask_prices[pos] = price;
            arena.ask_volumes[pos] = volume;
            arena.ask_order_counts[pos] = 1;
            arena.num_ask_levels = (n + 1) as u64;
        }
    }
}

fn remove_depth(
    arena: &mut LOBStateArena,
    side: u8,
    price: u32,
    volume: u32,
    order_fully_removed: bool,
) {
    if side == SIDE_BID {
        let n = (arena.num_bid_levels as usize).min(MAX_LEVELS_PER_SIDE);
        for i in 0..n {
            if arena.bid_prices[i] == price {
                if arena.bid_volumes[i] <= volume {
                    for j in i..(n - 1) {
                        arena.bid_prices[j] = arena.bid_prices[j + 1];
                        arena.bid_volumes[j] = arena.bid_volumes[j + 1];
                        arena.bid_order_counts[j] = arena.bid_order_counts[j + 1];
                    }
                    let new_n = n - 1;
                    arena.num_bid_levels = new_n as u64;
                    arena.bid_prices[new_n] = 0;
                    arena.bid_volumes[new_n] = 0;
                    arena.bid_order_counts[new_n] = 0;
                } else {
                    arena.bid_volumes[i] -= volume;
                    if order_fully_removed {
                        arena.bid_order_counts[i] = arena.bid_order_counts[i].saturating_sub(1);
                    }
                }
                return;
            }
        }
    } else {
        let n = (arena.num_ask_levels as usize).min(MAX_LEVELS_PER_SIDE);
        for i in 0..n {
            if arena.ask_prices[i] == price {
                if arena.ask_volumes[i] <= volume {
                    for j in i..(n - 1) {
                        arena.ask_prices[j] = arena.ask_prices[j + 1];
                        arena.ask_volumes[j] = arena.ask_volumes[j + 1];
                        arena.ask_order_counts[j] = arena.ask_order_counts[j + 1];
                    }
                    let new_n = n - 1;
                    arena.num_ask_levels = new_n as u64;
                    arena.ask_prices[new_n] = 0;
                    arena.ask_volumes[new_n] = 0;
                    arena.ask_order_counts[new_n] = 0;
                } else {
                    arena.ask_volumes[i] -= volume;
                    if order_fully_removed {
                        arena.ask_order_counts[i] = arena.ask_order_counts[i].saturating_sub(1);
                    }
                }
                return;
            }
        }
    }
}

#[inline(always)]
pub fn best_bid(arena: &LOBStateArena) -> (u32, u32) {
    if arena.num_bid_levels > 0 {
        (arena.bid_prices[0], arena.bid_volumes[0])
    } else {
        (0, 0)
    }
}

#[inline(always)]
pub fn best_ask(arena: &LOBStateArena) -> (u32, u32) {
    if arena.num_ask_levels > 0 {
        (arena.ask_prices[0], arena.ask_volumes[0])
    } else {
        (0, 0)
    }
}

#[inline(always)]
pub fn mid_price(arena: &LOBStateArena) -> f32 {
    let (bb_p, _) = best_bid(arena);
    let (ba_p, _) = best_ask(arena);
    if bb_p > 0 && ba_p > 0 {
        (bb_p as f32 + ba_p as f32) * 0.5
    } else if bb_p > 0 {
        bb_p as f32
    } else {
        ba_p as f32
    }
}

#[inline(always)]
pub fn micro_price(arena: &LOBStateArena) -> f32 {
    let (bb_p, bb_v) = best_bid(arena);
    let (ba_p, ba_v) = best_ask(arena);
    let total_v = (bb_v as u64) + (ba_v as u64);
    if total_v > 0 && bb_p > 0 && ba_p > 0 {
        (((bb_v as f64) * (ba_p as f64) + (ba_v as f64) * (bb_p as f64)) / (total_v as f64)) as f32
    } else {
        mid_price(arena)
    }
}

fn check_quote_flicker(
    arena: &mut LOBStateArena,
    action: u8,
    side: u8,
    price: u32,
    volume: u32,
    _ts: u64,
) -> bool {
    if action == ACTION_ADD || action == ACTION_REPLACE {
        let h_len = (arena.history_len as usize).min(HISTORY_CAPACITY);
        let h_head = (arena.history_head as usize) % HISTORY_CAPACITY;
        let lookback = h_len.min(16);
        for k in 1..=lookback {
            let idx = (h_head + HISTORY_CAPACITY - k) % HISTORY_CAPACITY;
            let snap = &arena.history[idx];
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
                arena.clock_mask[mask_idx] = 1;
                arena.total_spoof_volume = arena.total_spoof_volume.saturating_add(volume as u64);
                arena.spoof_cancels_count = arena.spoof_cancels_count.saturating_add(1);
                return true;
            }
        }
    }
    false
}

/// Processes a single Level-3 market event tick in `#![forbid(unsafe_code)]` Rust.
pub fn process_tick(
    arena: &mut LOBStateArena,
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

    arena.ticks_processed = arena.ticks_processed.saturating_add(1);
    arena.last_tick_timestamp_ns = timestamp_ns;

    let (prev_bb_p, prev_bb_v) = best_bid(arena);
    let (prev_ba_p, prev_ba_v) = best_ask(arena);

    let is_flicker = check_quote_flicker(arena, action, side, price, volume, timestamp_ns);

    match action {
        ACTION_ADD => {
            if arena.free_order_head != SLOT_EMPTY
                && (arena.free_order_head as usize) < MAX_ORDERS
                && arena.active_orders_count < MAX_ORDERS as u16
            {
                let slot = arena.free_order_head as usize;
                arena.free_order_head = arena.orders[slot].next_idx;

                let mut flags = FLAG_ACTIVE;
                if is_flicker {
                    flags |= FLAG_FLICKER;
                } else {
                    flags |= FLAG_CAUSAL;
                }

                arena.orders[slot] = OrderEntry {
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
                insert_order_slot(arena, order_id, slot);
                arena.active_orders_count += 1;

                add_depth(arena, side, price, volume);
            }
        }
        ACTION_CANCEL => {
            if let Some(slot) = find_order_slot(arena, order_id) {
                let p = arena.orders[slot].price;
                let v = arena.orders[slot].volume;
                let s = arena.orders[slot].side;
                let is_causal = (arena.orders[slot].flags & FLAG_CAUSAL) != 0;

                remove_depth(arena, s, p, v, true);
                remove_order_slot(arena, order_id);

                arena.orders[slot].flags = 0;
                arena.orders[slot].next_idx = arena.free_order_head;
                arena.free_order_head = slot as u16;
                arena.active_orders_count = arena.active_orders_count.saturating_sub(1);

                if !is_causal {
                    arena.spoof_cancels_count = arena.spoof_cancels_count.saturating_add(1);
                    arena.total_spoof_volume = arena.total_spoof_volume.saturating_add(v as u64);
                }
            }
        }
        ACTION_REPLACE => {
            if let Some(slot) = find_order_slot(arena, order_id) {
                let old_price = arena.orders[slot].price;
                let old_volume = arena.orders[slot].volume;
                let old_side = arena.orders[slot].side;

                // Decrement old level's order count because `add_depth` below increments
                // the destination level's order count by +1 (fixes +1 order_counts leak).
                remove_depth(arena, old_side, old_price, old_volume, true);

                let mut flags = FLAG_ACTIVE;
                if is_flicker {
                    flags |= FLAG_FLICKER;
                } else {
                    flags |= FLAG_CAUSAL;
                }

                arena.orders[slot].price = price;
                arena.orders[slot].volume = volume;
                arena.orders[slot].side = side;
                arena.orders[slot].flags = flags;
                arena.orders[slot].timestamp_ns = timestamp_ns;

                add_depth(arena, side, price, volume);
            }
        }
        ACTION_EXECUTE => {
            if let Some(slot) = find_order_slot(arena, order_id) {
                let exec_vol = core::cmp::min(arena.orders[slot].volume, volume);
                let s = arena.orders[slot].side;
                let p = arena.orders[slot].price;

                arena.orders[slot].volume -= exec_vol;
                let is_fully_executed = arena.orders[slot].volume == 0;
                remove_depth(arena, s, p, exec_vol, is_fully_executed);

                if is_fully_executed {
                    remove_order_slot(arena, order_id);
                    arena.orders[slot].flags = 0;
                    arena.orders[slot].next_idx = arena.free_order_head;
                    arena.free_order_head = slot as u16;
                    arena.active_orders_count = arena.active_orders_count.saturating_sub(1);
                }

                arena.trades_count = arena.trades_count.saturating_add(1);
                arena.total_trades_volume =
                    arena.total_trades_volume.saturating_add(exec_vol as u64);

                let mask_idx = if s == SIDE_BID {
                    0
                } else {
                    MAX_LEVELS_PER_SIDE
                };
                arena.nope_mask[mask_idx] = 1;
            }
        }
        _ => return -1,
    }

    // Cont, Kukanov & Stoikov (2014) OFI formulation
    let (new_bb_p, new_bb_v) = best_bid(arena);
    let (new_ba_p, new_ba_v) = best_ask(arena);

    let delta_bid_ofi = if prev_bb_p == 0 {
        new_bb_v as f32
    } else if new_bb_p == 0 {
        -(prev_bb_v as f32)
    } else {
        match new_bb_p.cmp(&prev_bb_p) {
            core::cmp::Ordering::Greater => new_bb_v as f32,
            core::cmp::Ordering::Equal => new_bb_v as f32 - prev_bb_v as f32,
            core::cmp::Ordering::Less => -(prev_bb_v as f32),
        }
    };

    let delta_ask_ofi = if prev_ba_p == 0 {
        new_ba_v as f32
    } else if new_ba_p == 0 {
        -(prev_ba_v as f32)
    } else {
        match new_ba_p.cmp(&prev_ba_p) {
            core::cmp::Ordering::Less => new_ba_v as f32,
            core::cmp::Ordering::Equal => new_ba_v as f32 - prev_ba_v as f32,
            core::cmp::Ordering::Greater => -(prev_ba_v as f32),
        }
    };

    let step_raw_ofi = delta_bid_ofi - delta_ask_ofi;
    arena.cum_raw_ofi += step_raw_ofi as f64;

    let step_purified_ofi = if is_flicker { 0.0 } else { step_raw_ofi };
    arena.cum_purified_ofi += step_purified_ofi as f64;

    let snap = DepthSnapshot {
        timestamp_ns,
        best_bid_price: new_bb_p,
        best_bid_volume: new_bb_v,
        best_ask_price: new_ba_p,
        best_ask_volume: new_ba_v,
        mid_price: mid_price(arena),
        micro_price: micro_price(arena),
        raw_ofi: step_raw_ofi,
        purified_ofi: step_purified_ofi,
        last_event_action: action,
        last_event_side: side,
        pad: [0; 2],
        last_event_price: price,
        last_event_volume: volume,
        pad_tail: [0; 80],
    };

    let head = (arena.history_head as usize) % HISTORY_CAPACITY;
    arena.history[head] = snap;
    arena.history_head = ((head + 1) % HISTORY_CAPACITY) as u64;
    if (arena.history_len as usize) < HISTORY_CAPACITY {
        arena.history_len += 1;
    }

    0
}

// ============================================================================
// 3-Point Discrete Morse Impulse Gate & Quantile Pullback (Theorem 7d–f)
// ============================================================================

/// Advances the 3-point discrete Morse impulse gate with 1-sample causal deferral
/// and scale-covariant `0.01 * sigma` tolerance.
pub fn step_morse_gate(morse: &mut MorseGateState, mid_price: f32, delta_t_ns: u64) -> i32 {
    if !mid_price.is_finite() {
        return -1;
    }
    let v = mid_price;

    if morse.v_curr == 0.0 && morse.total_steps == 0 && morse.total_glints == 0 {
        morse.v_curr = v;
        morse.v_prev1 = v;
        morse.v_prev2 = v;
        morse.gate_status = CLASSIFICATION_NOMINAL;
        return CLASSIFICATION_NOMINAL;
    }

    if morse.gate_status == CLASSIFICATION_PENDING_IMPULSE {
        let v_tm1 = morse.v_curr;
        let v_t = morse.pending_v;
        let v_tp1 = v;

        let delta_minus = v_t - v_tm1;
        let delta_plus = v_t - v_tp1;
        let i_morse = delta_minus * delta_plus;

        let return_diff = abs_f32(v_tp1 - v_tm1);
        let step_diff = abs_f32(v_tp1 - v_t);
        // Scale-covariant tolerance in observation units (1% of standard deviation)
        let sigma = fast_sqrt(morse.variance.max(1e-12));
        let eps = 0.01f32 * sigma;
        let same_dir = (v_tp1 - v_tm1) * delta_minus > 0.0;

        if i_morse > 0.0 && (return_diff <= eps || !same_dir || return_diff < step_diff) {
            morse.gate_status = CLASSIFICATION_GLINT_REJECTED;
            morse.total_glints = morse.total_glints.saturating_add(1);
            morse.v_curr = v_tp1;
            return CLASSIFICATION_GLINT_REJECTED;
        } else if same_dir && (step_diff <= eps || (return_diff > eps && step_diff <= return_diff))
        {
            morse.gate_status = CLASSIFICATION_STEP_MANEUVER;
            morse.total_steps = morse.total_steps.saturating_add(1);
            morse.v_prev2 = v_tm1;
            morse.v_prev1 = v_t;
            morse.v_curr = v_tp1;
            return CLASSIFICATION_STEP_MANEUVER;
        } else {
            morse.gate_status = CLASSIFICATION_NOMINAL;
            morse.v_prev2 = morse.v_prev1;
            morse.v_prev1 = morse.pending_v;
            morse.v_curr = v;
            return CLASSIFICATION_NOMINAL;
        }
    }

    let diff = abs_f32(v - morse.v_curr);
    let var_clamped = morse.variance.max(1e-12);
    let nis = (diff * diff) / var_clamped;

    let tau_ref = morse.tau_ref_ns.max(1) as f32;
    let dt_ratio = (delta_t_ns as f32 / tau_ref).clamp(0.001, 0.999);
    let phi_inv = inv_normal_cdf(1.0 - 0.5 * dt_ratio);
    let dynamic_threshold = morse.chi2_threshold * phi_inv.max(0.5);

    if nis > dynamic_threshold {
        morse.gate_status = CLASSIFICATION_PENDING_IMPULSE;
        morse.pending_v = v;
        morse.pending_dt_ns = delta_t_ns;
        morse.pending_nis = nis;
        CLASSIFICATION_PENDING_IMPULSE
    } else {
        morse.gate_status = CLASSIFICATION_NOMINAL;
        morse.v_prev2 = morse.v_prev1;
        morse.v_prev1 = morse.v_curr;
        morse.v_curr = v;
        let min_d2 = (diff * diff).max(1e-12 * var_clamped);
        morse.variance = 0.95 * var_clamped + 0.05 * min_d2;
        CLASSIFICATION_NOMINAL
    }
}

// ============================================================================
// so(C) Skew-Symmetric Triad Generator & Cayley Rotor in SO(C) (Theorems 1–6)
// ============================================================================

/// Computes the exact skew-symmetric generator matrix `M_{k, j} = sum_i u_i (W_{i,j,k} - W_{i,k,j})`
/// in `so(c)` (where `c = num_venues.clamp(2, MAX_CHANNELS)`).
pub fn compute_skew_generator(
    triad_tensor: &[f32; MAX_CHANNELS * MAX_CHANNELS * MAX_CHANNELS],
    market_regime: &[f32; MAX_CHANNELS],
    num_venues: u64,
) -> [[f64; MAX_CHANNELS]; MAX_CHANNELS] {
    let c = (num_venues as usize).clamp(2, MAX_CHANNELS);
    let mut m = [[0.0f64; MAX_CHANNELS]; MAX_CHANNELS];

    for (k, row) in m.iter_mut().enumerate().take(c) {
        for (j, cell) in row.iter_mut().enumerate().take(c) {
            if j == k {
                *cell = 0.0;
                continue;
            }
            let mut sum = 0.0f64;
            for (i, &u_i) in market_regime.iter().enumerate().take(c) {
                let w_ijk =
                    triad_tensor[i * MAX_CHANNELS * MAX_CHANNELS + j * MAX_CHANNELS + k] as f64;
                let w_ikj =
                    triad_tensor[i * MAX_CHANNELS * MAX_CHANNELS + k * MAX_CHANNELS + j] as f64;
                sum += (u_i as f64) * (w_ijk - w_ikj);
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
    m
}

/// Evaluates the `so(C)` skew-symmetric bilinear triad operator `B_W(u, v) = M v`.
pub fn eval_skew_triad_vector(
    triad_tensor: &[f32; MAX_CHANNELS * MAX_CHANNELS * MAX_CHANNELS],
    market_regime: &[f32; MAX_CHANNELS],
    venue_state: &[f32; MAX_CHANNELS],
    num_venues: u64,
) -> [f64; MAX_CHANNELS] {
    let c = (num_venues as usize).clamp(2, MAX_CHANNELS);
    let m = compute_skew_generator(triad_tensor, market_regime, num_venues);
    let mut out = [0.0f64; MAX_CHANNELS];
    for (k, out_k) in out.iter_mut().enumerate().take(c) {
        let mut acc = 0.0f64;
        for j in 0..c {
            acc += m[k][j] * (venue_state[j] as f64);
        }
        *out_k = acc;
    }
    out
}

/// Evaluates the `so(C)` triad tie-breaker via exact `SO(C)` Cayley rotor
/// `(I - (eta/2) M) v_new = (I + (eta/2) M) v_old` with Quad-SIMD spherical ULP polish.
pub fn evaluate_triad_tie_breaker(
    triad_tensor: &[f32; MAX_CHANNELS * MAX_CHANNELS * MAX_CHANNELS],
    market_regime: &[f32; MAX_CHANNELS],
    venue_state: &mut [f32; MAX_CHANNELS],
    num_venues: u64,
    eta: f32,
) -> f32 {
    let c = (num_venues as usize).clamp(2, MAX_CHANNELS);
    let eta64 = if eta.is_finite() { eta as f64 } else { 0.0 };
    if eta64 == 0.0 {
        return 0.0;
    }

    // 1. Skew-symmetric generator M_{k, j} in so(C)
    let m = compute_skew_generator(triad_tensor, market_regime, num_venues);
    let mut is_zero_gen = true;
    'check_zero: for row in m.iter().take(c) {
        for &val in row.iter().take(c) {
            if val != 0.0 {
                is_zero_gen = false;
                break 'check_zero;
            }
        }
    }
    if is_zero_gen {
        return 0.0;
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
            sum_rhs += (i_term + half_eta * m[i][j]) * (venue_state[j] as f64);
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
            venue_state[i] as f64
        };
        v_new[i] = v_new64[i] as f32;
    }

    // 4. Preserve exact float32 spherical norm via Quad-SIMD norm & ULP polish
    let mut initial_vec = [0.0f32; MAX_CHANNELS];
    initial_vec[..c].copy_from_slice(&venue_state[..c]);
    let initial_norm_sq = dot8_f32_simd(&initial_vec, &initial_vec);

    exact_sphere_ulp_polish(&mut v_new[..c], initial_norm_sq);

    let final_norm_sq = dot8_f32_simd(&v_new, &v_new);
    let drift = abs_f32(final_norm_sq - initial_norm_sq);
    venue_state[..c].copy_from_slice(&v_new[..c]);
    drift
}

// ============================================================================
// Batched Tick Processing, Parameter Setters & Level Order-Count Inspection
// ============================================================================

/// Processes a batch of `count` Level-3 market ticks in a single FFI call.
/// Returns `0` on success, or `-1` immediately if any tick has an invalid action/side.
pub fn process_ticks_batch(
    arena: &mut LOBStateArena,
    actions: &[u8],
    order_ids: &[u64],
    sides: &[u8],
    prices: &[u32],
    volumes: &[u32],
    timestamps_ns: &[u64],
) -> i32 {
    let n = actions.len();
    if order_ids.len() < n
        || sides.len() < n
        || prices.len() < n
        || volumes.len() < n
        || timestamps_ns.len() < n
    {
        return -1;
    }
    for i in 0..n {
        let rc = process_tick(
            arena,
            actions[i],
            order_ids[i],
            sides[i],
            prices[i],
            volumes[i],
            timestamps_ns[i],
        );
        if rc != 0 {
            return rc;
        }
    }
    0
}

/// Configures 3-point discrete Morse gate tuning parameters (`variance`, `chi2_threshold`, `tau_ref_ns`).
/// Passing `0.0` (or `0` for `tau_ref_ns`) leaves that parameter unchanged.
/// Rejects non-finite or negative floating-point parameters with `-1`.
pub fn set_morse_params(
    morse: &mut MorseGateState,
    variance: f32,
    chi2_threshold: f32,
    tau_ref_ns: u64,
) -> i32 {
    if !variance.is_finite() || variance < 0.0 || !chi2_threshold.is_finite() || chi2_threshold < 0.0 {
        return -1;
    }
    if variance > 0.0 {
        morse.variance = variance;
    }
    if chi2_threshold > 0.0 {
        morse.chi2_threshold = chi2_threshold;
    }
    if tau_ref_ns > 0 {
        morse.tau_ref_ns = tau_ref_ns;
    }
    0
}

/// Configures `so(C)` triad tie-breaker tensor (`512` floats), `venue_state` (`8` floats),
/// `market_regime` (`8` floats), and `num_venues` (`2..=8`, or `0` to leave unchanged).
pub fn set_triad_params(
    arena: &mut LOBStateArena,
    triad_tensor: Option<&[f32; MAX_CHANNELS * MAX_CHANNELS * MAX_CHANNELS]>,
    venue_state: Option<&[f32; MAX_CHANNELS]>,
    market_regime: Option<&[f32; MAX_CHANNELS]>,
    num_venues: u64,
) -> i32 {
    if num_venues != 0 && !(2..=MAX_CHANNELS as u64).contains(&num_venues) {
        return -1;
    }
    if let Some(t) = triad_tensor {
        if t.iter().any(|x| !x.is_finite()) {
            return -1;
        }
    }
    if let Some(v) = venue_state {
        if v.iter().any(|x| !x.is_finite()) {
            return -1;
        }
    }
    if let Some(m) = market_regime {
        if m.iter().any(|x| !x.is_finite()) {
            return -1;
        }
    }
    if let Some(t) = triad_tensor {
        arena.triad_tensor.copy_from_slice(t);
    }
    if let Some(v) = venue_state {
        arena.venue_state.copy_from_slice(v);
    }
    if let Some(m) = market_regime {
        arena.market_regime.copy_from_slice(m);
    }
    if num_venues != 0 {
        arena.num_venues = num_venues;
    }
    0
}

/// Returns the active order count at `(side, price)`, or `0` if that price level is empty,
/// or `-1` on invalid `side`.
pub fn get_level_order_count(arena: &LOBStateArena, side: u8, price: u32) -> i32 {
    if side == SIDE_BID {
        let n = (arena.num_bid_levels as usize).min(MAX_LEVELS_PER_SIDE);
        for i in 0..n {
            if arena.bid_prices[i] == price {
                return arena.bid_order_counts[i] as i32;
            }
        }
        0
    } else if side == SIDE_ASK {
        let n = (arena.num_ask_levels as usize).min(MAX_LEVELS_PER_SIDE);
        for i in 0..n {
            if arena.ask_prices[i] == price {
                return arena.ask_order_counts[i] as i32;
            }
        }
        0
    } else {
        -1
    }
}
