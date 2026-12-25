//! lob_triad_rs: Allocation-free `#![no_std]` Rust Quad-SIMD Level-3 Limit Order Book (LOB)
//! & Microstructure Tomography Kernel.
//!
//! Architecture (Tier 1 Safe Core / Thin FFI Shell):
//! - [`safe_core`] (`#![forbid(unsafe_code)]`): Pure `#![no_std]` mathematical primitives,
//!   L3 order book state machine, `H_clock (+) H_nope` quote-flicker quarantine, OFI accounting,
//!   3-point discrete Morse impulse gate, and `so(C)` Cayley rotor tie-breaker.
//! - `simd`: Isolated Quad-SIMD leaf kernels (`AVX2+FMA`, `SSE2`, `NEON`, `WASM128`, scalar).
//! - `lib.rs`: Static `#[repr(C, align(64))]` `LOBStateArena` (`254,720 B`) and 10 thin
//!   `extern "C"` FFI shims matching `include/lob_triad.h` with defensive null, alignment,
//!   bounds, and overlap guards.

#![cfg_attr(not(any(feature = "std", test, kani)), no_std)]

#[cfg(all(
    not(feature = "std"),
    not(test),
    not(kani),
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
    not(kani),
    not(feature = "external-panic-handler"),
    not(windows),
    not(target_arch = "wasm32")
))]
#[export_name = "rust_eh_personality"]
pub extern "C" fn lob_triad_eh_personality() {}

#[cfg(all(not(feature = "std"), not(test), not(kani), target_vendor = "apple"))]
#[link(name = "System")]
extern "C" {}

#[cfg(any(feature = "std", test, kani))]
extern crate std;

pub mod safe_core;
mod simd;
#[cfg(kani)]
mod kani_c_abi;

use core::mem::{align_of, offset_of, size_of};

// Re-export public math & SIMD helpers at crate root for backwards compatibility
pub use safe_core::{
    abs_f32, abs_f64, fast_ln, fast_sqrt_scalar_f32, fast_sqrt_scalar_f64,
};
pub use simd::{dot8_f32_simd, fast_sqrt, fast_sqrt_f64};

#[inline(always)]
pub fn approx_ln(x: f32) -> f32 {
    fast_ln(x)
}

#[inline(always)]
pub fn approx_sqrt(x: f32) -> f32 {
    fast_sqrt(x)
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

pub(crate) const SLOT_EMPTY: u16 = 0xFFFF;
pub(crate) const SLOT_TOMBSTONE: u16 = 0xFFFE;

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
#[derive(Clone, Copy, Debug, PartialEq)]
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
        safe_core::reset_arena(self);
    }

    #[inline(always)]
    pub fn best_bid(&self) -> (u32, u32) {
        safe_core::best_bid(self)
    }

    #[inline(always)]
    pub fn best_ask(&self) -> (u32, u32) {
        safe_core::best_ask(self)
    }

    #[inline(always)]
    pub fn mid_price(&self) -> f32 {
        safe_core::mid_price(self)
    }

    #[inline(always)]
    pub fn micro_price(&self) -> f32 {
        safe_core::micro_price(self)
    }

    pub fn process_tick(
        &mut self,
        action: u8,
        order_id: u64,
        side: u8,
        price: u32,
        volume: u32,
        timestamp_ns: u64,
    ) -> i32 {
        safe_core::process_tick(self, action, order_id, side, price, volume, timestamp_ns)
    }

    #[inline(always)]
    pub fn inv_normal_cdf(p: f32) -> f32 {
        safe_core::inv_normal_cdf(p)
    }

    #[inline(always)]
    pub fn approx_sqrt(x: f32) -> f32 {
        fast_sqrt(x)
    }

    #[inline(always)]
    pub fn approx_ln(x: f32) -> f32 {
        fast_ln(x)
    }

    pub fn step_morse_gate(&mut self, mid_price: f32, delta_t_ns: u64) -> i32 {
        safe_core::step_morse_gate(&mut self.morse, mid_price, delta_t_ns)
    }

    pub fn evaluate_triad_tie_breaker(&mut self, eta: f32) -> f32 {
        let drift = safe_core::evaluate_triad_tie_breaker(
            &self.triad_tensor,
            &self.market_regime,
            &mut self.venue_state,
            self.num_venues,
            eta,
        );
        self.last_spherical_drift = drift;
        drift
    }
}

// ============================================================================
// ANSI C-ABI Exported Functions (Thin Defensive FFI Shell)
// ============================================================================

#[inline(always)]
fn is_valid_arena_ptr(ptr: *const LOBStateArena) -> bool {
    !ptr.is_null() && ptr.is_aligned()
}

#[inline(always)]
fn is_valid_opt_out_ptr<T>(ptr: *mut T, arena_ptr: *const LOBStateArena) -> bool {
    if ptr.is_null() {
        return true;
    }
    if !ptr.is_aligned() {
        return false;
    }
    let out_start = ptr as usize;
    let out_end = out_start.saturating_add(size_of::<T>());
    let arena_start = arena_ptr as usize;
    let arena_end = arena_start.saturating_add(size_of::<LOBStateArena>());
    out_end <= arena_start || out_start >= arena_end
}

#[inline(always)]
fn byte_ranges_overlap(a_addr: usize, a_bytes: usize, b_addr: usize, b_bytes: usize) -> bool {
    if a_bytes == 0 || b_bytes == 0 {
        return false;
    }
    a_addr < b_addr.saturating_add(b_bytes) && b_addr < a_addr.saturating_add(a_bytes)
}

#[inline(always)]
fn is_valid_opt_in_slice<T>(ptr: *const T, count: usize, arena_ptr: *const LOBStateArena) -> bool {
    if ptr.is_null() {
        return count == 0;
    }
    if !ptr.is_aligned() {
        return false;
    }
    let Some(bytes) = count.checked_mul(size_of::<T>()) else {
        return false;
    };
    if bytes > isize::MAX as usize {
        return false;
    }
    !byte_ranges_overlap(
        ptr as usize,
        bytes,
        arena_ptr as usize,
        size_of::<LOBStateArena>(),
    )
}

/// Returns `sizeof(LOBStateArena)` in bytes (`254,720`).
#[no_mangle]
pub extern "C" fn lob_arena_size_bytes() -> usize {
    size_of::<LOBStateArena>()
}

/// Zero-initializes a 64-byte aligned `LOBStateArena` in-place (safe on uninitialized memory).
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to writable memory for `LOBStateArena`
/// (returns `-1` if null or misaligned).
#[no_mangle]
pub unsafe extern "C" fn lob_arena_init(arena_ptr: *mut LOBStateArena) -> i32 {
    if !is_valid_arena_ptr(arena_ptr) {
        return -1;
    }
    core::ptr::write_bytes(arena_ptr as *mut u8, 0, size_of::<LOBStateArena>());
    safe_core::init_arena_defaults(&mut *arena_ptr);
    0
}

/// Resets a 64-byte aligned `LOBStateArena`.
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to an initialized `LOBStateArena`
/// (returns `-1` if null or misaligned).
#[no_mangle]
pub unsafe extern "C" fn lob_arena_reset(arena_ptr: *mut LOBStateArena) -> i32 {
    if !is_valid_arena_ptr(arena_ptr) {
        return -1;
    }
    safe_core::reset_arena(&mut *arena_ptr);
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
    safe_core::process_tick(
        &mut *arena_ptr,
        action,
        order_id,
        side,
        price,
        volume,
        timestamp_ns,
    )
}

/// Extracts top of book (best bid and best ask price/volume).
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to `LOBStateArena`.
/// Non-null output pointers must be aligned, non-overlapping with `arena_ptr`, and point to writable `u32` memory.
#[no_mangle]
pub unsafe extern "C" fn lob_arena_get_top_of_book(
    arena_ptr: *const LOBStateArena,
    best_bid_p: *mut u32,
    best_bid_v: *mut u32,
    best_ask_p: *mut u32,
    best_ask_v: *mut u32,
) -> i32 {
    if !is_valid_arena_ptr(arena_ptr)
        || !is_valid_opt_out_ptr(best_bid_p, arena_ptr)
        || !is_valid_opt_out_ptr(best_bid_v, arena_ptr)
        || !is_valid_opt_out_ptr(best_ask_p, arena_ptr)
        || !is_valid_opt_out_ptr(best_ask_v, arena_ptr)
    {
        return -1;
    }
    let arena = &*arena_ptr;
    let (bb_p, bb_v) = safe_core::best_bid(arena);
    let (ba_p, ba_v) = safe_core::best_ask(arena);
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
    safe_core::micro_price(&*arena_ptr)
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
    safe_core::mid_price(&*arena_ptr)
}

/// Returns cumulative Order Flow Imbalance (raw and purified).
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to `LOBStateArena`.
/// Non-null output pointers must be aligned, non-overlapping with `arena_ptr`, and point to writable `f64` memory.
#[no_mangle]
pub unsafe extern "C" fn lob_arena_get_ofi(
    arena_ptr: *const LOBStateArena,
    raw_ofi: *mut f64,
    purified_ofi: *mut f64,
) -> i32 {
    if !is_valid_arena_ptr(arena_ptr)
        || !is_valid_opt_out_ptr(raw_ofi, arena_ptr)
        || !is_valid_opt_out_ptr(purified_ofi, arena_ptr)
    {
        return -1;
    }
    let arena = &*arena_ptr;
    if !raw_ofi.is_null() {
        *raw_ofi = arena.cum_raw_ofi;
    }
    if !purified_ofi.is_null() {
        *purified_ofi = arena.cum_purified_ofi;
    }
    0
}

#[inline(always)]
fn is_finite_f32_bits(x: f32) -> bool {
    (x.to_bits() & 0x7f80_0000) != 0x7f80_0000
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
    if !is_valid_arena_ptr(arena_ptr) || !is_finite_f32_bits(mid_price) {
        return -1;
    }
    safe_core::step_morse_gate(&mut (*arena_ptr).morse, mid_price, delta_t_ns)
}

/// Evaluates the `so(C)` triad tie-breaker with Cayley rotor update.
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to `LOBStateArena`.
/// If `drift_out` is non-null, it must be aligned, non-overlapping with `arena_ptr`, and point to writable `f32` memory.
#[no_mangle]
pub unsafe extern "C" fn lob_arena_evaluate_triad(
    arena_ptr: *mut LOBStateArena,
    eta: f32,
    drift_out: *mut f32,
) -> i32 {
    if !is_valid_arena_ptr(arena_ptr)
        || !is_finite_f32_bits(eta)
        || !is_valid_opt_out_ptr(drift_out, arena_ptr)
    {
        return -1;
    }
    let drift = (*arena_ptr).evaluate_triad_tie_breaker(eta);
    if !drift_out.is_null() {
        *drift_out = drift;
    }
    0
}

/// Evaluates Peter Acklam's inverse standard normal CDF `Phi^{-1}(p)` in `f32`.
#[no_mangle]
pub extern "C" fn lob_inv_normal_cdf_f32(p: f32) -> f32 {
    safe_core::inv_normal_cdf(p)
}

/// Processes a columnar batch of `count` Level-3 market event ticks in a single FFI call.
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to an initialized `LOBStateArena`.
/// When `count > 0`, all six input array pointers must be non-null, properly aligned,
/// non-overlapping with `arena_ptr`, and valid for `count` elements.
#[no_mangle]
pub unsafe extern "C" fn lob_arena_process_ticks_batch(
    arena_ptr: *mut LOBStateArena,
    actions: *const u8,
    order_ids: *const u64,
    sides: *const u8,
    prices: *const u32,
    volumes: *const u32,
    timestamps_ns: *const u64,
    count: usize,
) -> i32 {
    if !is_valid_arena_ptr(arena_ptr) {
        return -1;
    }
    if count == 0 {
        return 0;
    }
    if !is_valid_opt_in_slice(actions, count, arena_ptr)
        || !is_valid_opt_in_slice(order_ids, count, arena_ptr)
        || !is_valid_opt_in_slice(sides, count, arena_ptr)
        || !is_valid_opt_in_slice(prices, count, arena_ptr)
        || !is_valid_opt_in_slice(volumes, count, arena_ptr)
        || !is_valid_opt_in_slice(timestamps_ns, count, arena_ptr)
    {
        return -1;
    }
    let actions_s = core::slice::from_raw_parts(actions, count);
    let order_ids_s = core::slice::from_raw_parts(order_ids, count);
    let sides_s = core::slice::from_raw_parts(sides, count);
    let prices_s = core::slice::from_raw_parts(prices, count);
    let volumes_s = core::slice::from_raw_parts(volumes, count);
    let timestamps_s = core::slice::from_raw_parts(timestamps_ns, count);
    safe_core::process_ticks_batch(
        &mut *arena_ptr,
        actions_s,
        order_ids_s,
        sides_s,
        prices_s,
        volumes_s,
        timestamps_s,
    )
}

/// Sets discrete Morse gate parameters (`variance`, `chi2_threshold`, `tau_ref_ns`).
/// Passing `0.0` (or `0` for `tau_ref_ns`) leaves that parameter unchanged.
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to `LOBStateArena`.
#[no_mangle]
pub unsafe extern "C" fn lob_arena_set_morse_params(
    arena_ptr: *mut LOBStateArena,
    variance: f32,
    chi2_threshold: f32,
    tau_ref_ns: u64,
) -> i32 {
    if !is_valid_arena_ptr(arena_ptr) {
        return -1;
    }
    safe_core::set_morse_params(&mut (*arena_ptr).morse, variance, chi2_threshold, tau_ref_ns)
}

/// Sets `so(C)` triad tie-breaker parameters (`triad_tensor` [512], `venue_state` [8],
/// `market_regime` [8], `num_venues` in `2..=8` or `0` to leave unchanged).
/// Any pointer argument may be NULL to keep the existing arena buffer unchanged.
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to `LOBStateArena`.
/// Non-null input pointers must be aligned, non-overlapping with `arena_ptr`, and readable for
/// their required element counts (`512`, `8`, `8`).
#[no_mangle]
pub unsafe extern "C" fn lob_arena_set_triad_params(
    arena_ptr: *mut LOBStateArena,
    triad_tensor: *const f32,
    venue_state: *const f32,
    market_regime: *const f32,
    num_venues: u64,
) -> i32 {
    if !is_valid_arena_ptr(arena_ptr) {
        return -1;
    }
    const TENSOR_LEN: usize = MAX_CHANNELS * MAX_CHANNELS * MAX_CHANNELS;
    if (!triad_tensor.is_null() && !is_valid_opt_in_slice(triad_tensor, TENSOR_LEN, arena_ptr))
        || (!venue_state.is_null() && !is_valid_opt_in_slice(venue_state, MAX_CHANNELS, arena_ptr))
        || (!market_regime.is_null()
            && !is_valid_opt_in_slice(market_regime, MAX_CHANNELS, arena_ptr))
    {
        return -1;
    }
    let t_opt = if triad_tensor.is_null() {
        None
    } else {
        Some(&*(triad_tensor as *const [f32; TENSOR_LEN]))
    };
    let v_opt = if venue_state.is_null() {
        None
    } else {
        Some(&*(venue_state as *const [f32; MAX_CHANNELS]))
    };
    let m_opt = if market_regime.is_null() {
        None
    } else {
        Some(&*(market_regime as *const [f32; MAX_CHANNELS]))
    };
    safe_core::set_triad_params(&mut *arena_ptr, t_opt, v_opt, m_opt, num_venues)
}

/// Reads the current `venue_state` (`8` floats) and `num_venues` from `LOBStateArena`.
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to `LOBStateArena`.
/// If non-null, `venue_state_out` must be aligned, non-overlapping, and writable for `8` floats.
#[no_mangle]
pub unsafe extern "C" fn lob_arena_get_triad_state(
    arena_ptr: *const LOBStateArena,
    venue_state_out: *mut f32,
    num_venues_out: *mut u64,
) -> i32 {
    if !is_valid_arena_ptr(arena_ptr) || !is_valid_opt_out_ptr(num_venues_out, arena_ptr) {
        return -1;
    }
    if !venue_state_out.is_null()
        && (!venue_state_out.is_aligned()
            || byte_ranges_overlap(
                venue_state_out as usize,
                MAX_CHANNELS * size_of::<f32>(),
                arena_ptr as usize,
                size_of::<LOBStateArena>(),
            ))
    {
        return -1;
    }
    let arena = &*arena_ptr;
    if !venue_state_out.is_null() {
        core::ptr::copy_nonoverlapping(arena.venue_state.as_ptr(), venue_state_out, MAX_CHANNELS);
    }
    if !num_venues_out.is_null() {
        *num_venues_out = arena.num_venues;
    }
    0
}

/// Returns the active order count at price level `(side, price)`, or `0` if absent, or `-1` on invalid input.
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to `LOBStateArena`.
#[no_mangle]
pub unsafe extern "C" fn lob_arena_get_level_order_count(
    arena_ptr: *const LOBStateArena,
    side: u8,
    price: u32,
) -> i32 {
    if !is_valid_arena_ptr(arena_ptr) {
        return -1;
    }
    safe_core::get_level_order_count(&*arena_ptr, side, price)
}

/// Reads core arena telemetry counters (any output pointer may be NULL).
///
/// # Safety
/// `arena_ptr` must be a valid 64-byte aligned pointer to `LOBStateArena`.
/// Non-null output pointers must be aligned and non-overlapping with `arena_ptr`.
#[no_mangle]
pub unsafe extern "C" fn lob_arena_get_telemetry(
    arena_ptr: *const LOBStateArena,
    ticks_processed: *mut u64,
    trades_count: *mut u64,
    total_trades_volume: *mut u64,
    spoof_cancels_count: *mut u64,
    total_spoof_volume: *mut u64,
    active_orders_count: *mut u16,
) -> i32 {
    if !is_valid_arena_ptr(arena_ptr)
        || !is_valid_opt_out_ptr(ticks_processed, arena_ptr)
        || !is_valid_opt_out_ptr(trades_count, arena_ptr)
        || !is_valid_opt_out_ptr(total_trades_volume, arena_ptr)
        || !is_valid_opt_out_ptr(spoof_cancels_count, arena_ptr)
        || !is_valid_opt_out_ptr(total_spoof_volume, arena_ptr)
        || !is_valid_opt_out_ptr(active_orders_count, arena_ptr)
    {
        return -1;
    }
    let arena = &*arena_ptr;
    if !ticks_processed.is_null() {
        *ticks_processed = arena.ticks_processed;
    }
    if !trades_count.is_null() {
        *trades_count = arena.trades_count;
    }
    if !total_trades_volume.is_null() {
        *total_trades_volume = arena.total_trades_volume;
    }
    if !spoof_cancels_count.is_null() {
        *spoof_cancels_count = arena.spoof_cancels_count;
    }
    if !total_spoof_volume.is_null() {
        *total_spoof_volume = arena.total_spoof_volume;
    }
    if !active_orders_count.is_null() {
        *active_orders_count = arena.active_orders_count;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::boxed::Box;

    fn alloc_arena() -> Box<LOBStateArena> {
        let layout = std::alloc::Layout::new::<LOBStateArena>();
        unsafe {
            let raw = std::alloc::alloc(layout) as *mut LOBStateArena;
            assert!(!raw.is_null());
            assert_eq!(lob_arena_init(raw), 0);
            Box::from_raw(raw)
        }
    }

    #[test]
    fn test_arena_size_statically_asserted_under_1_5mb() {
        let sz = size_of::<LOBStateArena>();
        assert_eq!(sz, ARENA_SIZE_BYTES);
        assert!(sz <= ARENA_MAX_CEILING_BYTES);
        assert_eq!(align_of::<LOBStateArena>(), 64);
    }

    #[test]
    fn test_l3_order_book_add_cancel_replace_execute() {
        let mut arena = alloc_arena();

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
        let mut arena = alloc_arena();

        let num_ticks = if cfg!(miri) { 256 } else { 50_000 };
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
        let mut arena = alloc_arena();

        arena.process_tick(ACTION_ADD, 100, SIDE_BID, 10000, 100, 10_000_000);
        arena.process_tick(ACTION_CANCEL, 100, SIDE_BID, 10000, 100, 10_000_100);
        arena.process_tick(ACTION_ADD, 101, SIDE_BID, 10000, 100, 10_000_200);

        assert_eq!(arena.clock_mask[0], 1);
        assert!(arena.spoof_cancels_count >= 1);
        assert_ne!(arena.cum_raw_ofi, arena.cum_purified_ofi);
    }

    #[test]
    fn test_morse_impulse_glint_rejection() {
        let mut arena = alloc_arena();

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
        let mut arena = alloc_arena();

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
        let mut arena = alloc_arena();

        arena.triad_tensor[8] = 1.5;
        arena.triad_tensor[1] = -1.5;

        let drift = arena.evaluate_triad_tie_breaker(0.01);
        assert_eq!(drift, 0.0, "Expected exact 0.0 spherical drift, got {drift}");
    }

    #[test]
    fn test_so_c_tie_breaker_parity_resolution() {
        let mut arena = alloc_arena();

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
        let mut arena = alloc_arena();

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

        let mut arena = alloc_arena();
        let arena_ptr: *mut LOBStateArena = &mut *arena;
        unsafe {
            assert_eq!(lob_arena_init(core::ptr::null_mut()), -1);
            assert_eq!(lob_arena_reset(core::ptr::null_mut()), -1);
            assert_eq!(lob_arena_reset(arena_ptr), 0);

            // Reject invalid side, invalid action, and non-finite inputs
            assert_eq!(
                lob_arena_process_tick(arena_ptr, ACTION_ADD, 1, 9, 10000, 10, 1),
                -1
            );
            assert_eq!(
                lob_arena_step_morse_gate(arena_ptr, f32::NAN, 1_000),
                -1
            );
            assert_eq!(
                lob_arena_evaluate_triad(arena_ptr, f32::INFINITY, core::ptr::null_mut()),
                -1
            );

            // Reject overlapping & misaligned out pointers
            assert_eq!(
                lob_arena_evaluate_triad(
                    arena_ptr,
                    0.01,
                    arena_ptr as *mut f32,
                ),
                -1
            );
            let mut unaligned = [0u64; 2];
            let unaligned_bytes = unaligned.as_mut_ptr() as *mut u8;
            let mis_u32 = unaligned_bytes.add(1) as *mut u32;
            let mis_f64 = unaligned_bytes.add(1) as *mut f64;
            let mis_f32 = unaligned_bytes.add(1) as *mut f32;
            assert_eq!(
                lob_arena_get_top_of_book(
                    arena_ptr as *const _,
                    mis_u32,
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                ),
                -1
            );
            assert_eq!(
                lob_arena_get_ofi(arena_ptr as *const _, mis_f64, core::ptr::null_mut()),
                -1
            );
            assert_eq!(lob_arena_evaluate_triad(arena_ptr, 0.01, mis_f32), -1);

            assert_eq!(
                lob_arena_process_tick(arena_ptr, ACTION_ADD, 55, SIDE_BID, 10000, 10, 1_000_000),
                0
            );

            let (mut bb_p, mut bb_v, mut ba_p, mut ba_v) = (0u32, 0u32, 0u32, 0u32);
            assert_eq!(
                lob_arena_get_top_of_book(
                    arena_ptr as *const _,
                    &mut bb_p as *mut _,
                    &mut bb_v as *mut _,
                    &mut ba_p as *mut _,
                    &mut ba_v as *mut _,
                ),
                0
            );
            assert_eq!((bb_p, bb_v), (10000, 10));
            assert_eq!(lob_arena_get_micro_price(arena_ptr as *const _), 10000.0);
            assert_eq!(lob_arena_get_mid_price(arena_ptr as *const _), 10000.0);

            let mut drift = 0.0f32;
            assert_eq!(
                lob_arena_evaluate_triad(arena_ptr, 0.01, &mut drift as *mut _),
                0
            );
            assert_eq!(drift, 0.0);
        }
    }

    #[test]
    fn test_fast_math_edge_cases_and_subnormals() {
        // Miri intentionally injects slight random rounding error on std `f32::ln`
        let ln_ulp_tol: i64 = if cfg!(miri) { 8 } else { 1 };
        for &val in &[1e-40f32, 1e-12, 0.01, 0.5, 1.0, 2.0, 100.0, 1e10] {
            let s_hw = fast_sqrt(val);
            let s_sc = fast_sqrt_scalar_f32(val);
            assert!((s_hw.to_bits() as i64 - val.sqrt().to_bits() as i64).abs() <= 1);
            assert!((s_sc.to_bits() as i64 - val.sqrt().to_bits() as i64).abs() <= 1);
            let l = fast_ln(val);
            assert!(
                (l.to_bits() as i64 - val.ln().to_bits() as i64).abs() <= ln_ulp_tol,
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

    #[test]
    fn test_inv_normal_cdf_acklam_accuracy_and_continuity() {
        // Reference Phi^{-1}(p) values to 8 decimal places
        let cases: [(f32, f64); 8] = [
            (0.01, -2.32634787),
            (0.10, -1.28155157),
            (0.50, 0.0),
            (0.75, 0.67448975),
            (0.90, 1.28155157),
            (0.92, 1.40507156),
            (0.95, 1.64485363),
            (0.99, 2.32634787),
        ];
        for (p, expected) in cases {
            let got = safe_core::inv_normal_cdf(p) as f64;
            assert!(
                (got - expected).abs() < 1e-5,
                "inv_normal_cdf({p}) = {got}, expected {expected}, err = {}",
                (got - expected).abs()
            );
            assert_eq!(lob_inv_normal_cdf_f32(p), safe_core::inv_normal_cdf(p));
        }

        // Smooth continuity across |q| = 0.42 (p = 0.08 and p = 0.92) where the old bug had a 22x cliff
        let z_lo_minus = safe_core::inv_normal_cdf(0.0799);
        let z_lo_exact = safe_core::inv_normal_cdf(0.0800);
        let z_lo_plus = safe_core::inv_normal_cdf(0.0801);
        assert!(z_lo_minus < z_lo_exact && z_lo_exact < z_lo_plus);
        assert!((z_lo_plus - z_lo_minus).abs() < 2e-3);

        let z_hi_minus = safe_core::inv_normal_cdf(0.9199);
        let z_hi_exact = safe_core::inv_normal_cdf(0.9200);
        let z_hi_plus = safe_core::inv_normal_cdf(0.9201);
        assert!(z_hi_minus < z_hi_exact && z_hi_exact < z_hi_plus);
        assert!((z_hi_plus - z_hi_minus).abs() < 2e-3);
        assert!((z_lo_exact + z_hi_exact).abs() < 1e-5);
    }

    #[test]
    fn test_tombstone_free_knuth_r_12000_cycles_and_replace_order_counts() {
        let mut arena = alloc_arena();

        // Keep 64 resting orders on bid & ask while churning >12,000 add/cancel cycles
        for k in 0..64u64 {
            assert_eq!(
                arena.process_tick(ACTION_ADD, 1 + k, SIDE_BID, 10000 - (k as u32), 10, k * 10),
                0
            );
        }

        let cycles: u64 = if cfg!(miri) { 256 } else { 12_000 };
        for c in 0..cycles {
            let oid = 10_000 + c;
            let p = 10050 + ((c % 16) as u32);
            assert_eq!(arena.process_tick(ACTION_ADD, oid, SIDE_ASK, p, 25, c * 100 + 1), 0);
            assert_eq!(arena.process_tick(ACTION_CANCEL, oid, SIDE_ASK, p, 25, c * 100 + 2), 0);
        }

        // Zero tombstones anywhere in order_lookup[4096]
        assert!(
            arena.order_lookup.iter().all(|&s| s != SLOT_TOMBSTONE),
            "Found tombstones in order_lookup after Knuth Algorithm R deletion"
        );
        assert_eq!(arena.active_orders_count, 64);

        // Average probe length must stay O(1) (no linear degradation!)
        let mut total_probes = 0usize;
        for k in 0..64u64 {
            total_probes += safe_core::order_lookup_probe_steps(&arena, 1 + k);
        }
        // Also probe 256 absent IDs
        for k in 0..256u64 {
            total_probes += safe_core::order_lookup_probe_steps(&arena, 999_000 + k);
        }
        let avg_probes = (total_probes as f64) / 320.0;
        assert!(
            avg_probes < 3.0,
            "Probe length degraded after {cycles} add/cancel cycles: avg_probes={avg_probes}"
        );

        // Exact order_counts across repeated ACTION_REPLACE (same-level and cross-level)
        assert_eq!(arena.process_tick(ACTION_ADD, 500_001, SIDE_BID, 10100, 10, 1), 0);
        assert_eq!(arena.process_tick(ACTION_ADD, 500_002, SIDE_BID, 10100, 20, 2), 0);
        assert_eq!(safe_core::get_level_order_count(&arena, SIDE_BID, 10100), 2);

        for r in 0..500u32 {
            // Same-price volume replace must NOT leak order_counts
            assert_eq!(
                arena.process_tick(ACTION_REPLACE, 500_001, SIDE_BID, 10100, 10 + (r % 5), 10 + r as u64),
                0
            );
            assert_eq!(safe_core::get_level_order_count(&arena, SIDE_BID, 10100), 2);
            // Cross-price replace must move count cleanly between levels
            assert_eq!(
                arena.process_tick(ACTION_REPLACE, 500_001, SIDE_BID, 10101, 15, 20 + r as u64),
                0
            );
            assert_eq!(safe_core::get_level_order_count(&arena, SIDE_BID, 10100), 1);
            assert_eq!(safe_core::get_level_order_count(&arena, SIDE_BID, 10101), 1);
            assert_eq!(
                arena.process_tick(ACTION_REPLACE, 500_001, SIDE_BID, 10100, 10, 30 + r as u64),
                0
            );
            assert_eq!(safe_core::get_level_order_count(&arena, SIDE_BID, 10100), 2);
            assert_eq!(safe_core::get_level_order_count(&arena, SIDE_BID, 10101), 0);
        }

        // Verify full-table (4096/4096) Knuth R deletion correctness when not under Miri
        if !cfg!(miri) {
            let mut full = alloc_arena();
            for i in 1..=(MAX_ORDERS as u64) {
                let p = 10000 + ((i % 100) as u32);
                assert_eq!(full.process_tick(ACTION_ADD, i, SIDE_BID, p, 1, i), 0);
            }
            assert_eq!(full.active_orders_count, MAX_ORDERS as u16);
            // Cancel half of the orders from a 100%-full table and ensure all remaining are still found
            for i in (1..=(MAX_ORDERS as u64)).step_by(2) {
                assert_eq!(full.process_tick(ACTION_CANCEL, i, SIDE_BID, 10000, 1, i + 10_000), 0);
            }
            assert_eq!(full.active_orders_count, (MAX_ORDERS / 2) as u16);
            assert!(full.order_lookup.iter().all(|&s| s != SLOT_TOMBSTONE));
            for i in (2..=(MAX_ORDERS as u64)).step_by(2) {
                assert_eq!(full.process_tick(ACTION_CANCEL, i, SIDE_BID, 10000, 1, i + 20_000), 0);
            }
            assert_eq!(full.active_orders_count, 0);
            assert_eq!(full.num_bid_levels, 0);
        }
    }

    #[test]
    fn test_batch_ticks_and_param_setters_c_abi() {
        let mut a_single = alloc_arena();
        let mut a_batch = alloc_arena();

        let actions = [ACTION_ADD, ACTION_ADD, ACTION_REPLACE, ACTION_EXECUTE, ACTION_CANCEL];
        let oids = [1u64, 2, 2, 1, 2];
        let sides = [SIDE_BID, SIDE_ASK, SIDE_ASK, SIDE_BID, SIDE_ASK];
        let prices = [10000u32, 10050, 10045, 10000, 10045];
        let vols = [20u32, 30, 25, 10, 25];
        let ts = [100u64, 200, 300, 400, 500];

        for i in 0..actions.len() {
            assert_eq!(
                a_single.process_tick(actions[i], oids[i], sides[i], prices[i], vols[i], ts[i]),
                0
            );
        }
        unsafe {
            assert_eq!(
                lob_arena_process_ticks_batch(
                    &mut *a_batch,
                    actions.as_ptr(),
                    oids.as_ptr(),
                    sides.as_ptr(),
                    prices.as_ptr(),
                    vols.as_ptr(),
                    ts.as_ptr(),
                    actions.len()
                ),
                0
            );
            assert_eq!(a_single.best_bid(), a_batch.best_bid());
            assert_eq!(a_single.best_ask(), a_batch.best_ask());
            assert_eq!(a_single.cum_raw_ofi, a_batch.cum_raw_ofi);
            assert_eq!(lob_arena_get_level_order_count(&*a_batch, SIDE_BID, 10000), 1);
            assert_eq!(lob_arena_get_level_order_count(&*a_batch, SIDE_ASK, 10045), 0);

            assert_eq!(lob_arena_set_morse_params(&mut *a_batch, 2.5, 15.0, 500_000), 0);
            assert_eq!(a_batch.morse.variance, 2.5);
            assert_eq!(a_batch.morse.chi2_threshold, 15.0);
            assert_eq!(a_batch.morse.tau_ref_ns, 500_000);
            assert_eq!(lob_arena_set_morse_params(&mut *a_batch, f32::NAN, 0.0, 0), -1);

            let mut tensor = [0.0f32; MAX_CHANNELS * MAX_CHANNELS * MAX_CHANNELS];
            tensor[8] = 2.0;
            tensor[1] = -2.0;
            let vs = [0.6f32, 0.8, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
            let mr = [1.0f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
            assert_eq!(
                lob_arena_set_triad_params(&mut *a_batch, tensor.as_ptr(), vs.as_ptr(), mr.as_ptr(), 2),
                0
            );
            let mut vs_out = [0.0f32; MAX_CHANNELS];
            let mut nv_out = 0u64;
            assert_eq!(lob_arena_get_triad_state(&*a_batch, vs_out.as_mut_ptr(), &mut nv_out), 0);
            assert_eq!(nv_out, 2);
            assert_eq!(vs_out[0], 0.6);
            assert_eq!(vs_out[1], 0.8);
            assert_eq!(
                lob_arena_set_triad_params(&mut *a_batch, core::ptr::null(), core::ptr::null(), core::ptr::null(), 99),
                -1
            );
        }
    }
}
