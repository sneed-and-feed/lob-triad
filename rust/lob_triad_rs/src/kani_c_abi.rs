//! Exhaustive Kani CBMC C-ABI defensive boundary harnesses for ALL 17 exported symbols
//! in `include/lob_triad.h`.
//!
//! Each harness uses per-arm `match case` dispatch so CBMC prunes defensive early-exit
//! checks (`NULL`, misaligned `addr % 64 != 0`, out-of-range action/side/venue counts,
//! overlapping/aliased pointers, and symbolic `NaN`/`±Inf`) during symex with zero UB.

use crate::*;
use core::ptr;

const FAKE_ALIGNED_BASE: usize = 0x10_0000;

/// Concrete 64B-aligned zero-initialized arena for defensive checks after alignment validation.
static mut KANI_ARENA: LOBStateArena = LOBStateArena::new_const();

#[inline(always)]
fn kani_arena_ptr() -> *mut LOBStateArena {
    core::ptr::addr_of_mut!(KANI_ARENA)
}

#[inline(always)]
fn misaligned_arena_ptr() -> *mut LOBStateArena {
    let offset: usize = kani::any();
    kani::assume(offset > 0 && offset < 64);
    (FAKE_ALIGNED_BASE + offset) as *mut LOBStateArena
}

#[inline(always)]
fn aligned_fake_arena_ptr() -> *mut LOBStateArena {
    FAKE_ALIGNED_BASE as *mut LOBStateArena
}

/// Symbol 1: `lob_arena_size_bytes`
#[kani::proof]
#[kani::unwind(2)]
fn kani_c_abi_01_lob_arena_size_bytes() {
    let sz = lob_arena_size_bytes();
    assert_eq!(sz, ARENA_SIZE_BYTES);
    assert_eq!(sz % 64, 0);
    assert!(sz <= ARENA_MAX_CEILING_BYTES);
}

/// Symbol 2: `lob_arena_init` (NULL + symbolic misaligned addr % 64 != 0)
#[kani::proof]
#[kani::unwind(2)]
fn kani_c_abi_02_lob_arena_init_guards() {
    unsafe {
        if kani::any() {
            assert_eq!(lob_arena_init(ptr::null_mut()), -1);
        } else {
            assert_eq!(lob_arena_init(misaligned_arena_ptr()), -1);
        }
    }
}

/// Symbol 3: `lob_arena_reset` (NULL + symbolic misaligned addr % 64 != 0)
#[kani::proof]
#[kani::unwind(2)]
fn kani_c_abi_03_lob_arena_reset_guards() {
    unsafe {
        if kani::any() {
            assert_eq!(lob_arena_reset(ptr::null_mut()), -1);
        } else {
            assert_eq!(lob_arena_reset(misaligned_arena_ptr()), -1);
        }
    }
}

/// Symbol 4: `lob_arena_process_tick` (NULL, misaligned, invalid action/side)
#[kani::proof]
#[kani::unwind(2)]
fn kani_c_abi_04_lob_arena_process_tick_guards() {
    assert_ne!((misaligned_arena_ptr() as usize) % 64, 0);
    let order_id: u64 = kani::any();
    let price: u32 = kani::any();
    let volume: u32 = kani::any();
    let ts: u64 = kani::any();
    let case: u8 = kani::any();
    unsafe {
        match case {
            0 => assert_eq!(lob_arena_process_tick(ptr::null_mut(), ACTION_ADD, order_id, SIDE_BID, price, volume, ts), -1),
            1 => assert_eq!(lob_arena_process_tick((FAKE_ALIGNED_BASE + 1) as *mut LOBStateArena, ACTION_ADD, order_id, SIDE_BID, price, volume, ts), -1),
            2 => assert_eq!(lob_arena_process_tick((FAKE_ALIGNED_BASE + 32) as *mut LOBStateArena, ACTION_ADD, order_id, SIDE_BID, price, volume, ts), -1),
            3 => assert_eq!(lob_arena_process_tick((FAKE_ALIGNED_BASE + 63) as *mut LOBStateArena, ACTION_ADD, order_id, SIDE_BID, price, volume, ts), -1),
            4 => assert_eq!(lob_arena_process_tick(kani_arena_ptr(), ACTION_ADD, order_id, 2, price, volume, ts), -1),
            5 => assert_eq!(lob_arena_process_tick(kani_arena_ptr(), ACTION_ADD, order_id, u8::MAX, price, volume, ts), -1),
            6 => assert_eq!(lob_arena_process_tick(kani_arena_ptr(), 0, order_id, SIDE_BID, price, volume, ts), -1),
            7 => assert_eq!(lob_arena_process_tick(kani_arena_ptr(), 5, order_id, SIDE_BID, price, volume, ts), -1),
            8 => assert_eq!(lob_arena_process_tick(kani_arena_ptr(), u8::MAX, order_id, SIDE_BID, price, volume, ts), -1),
            _ => {}
        }
    }
}

/// Symbol 5: `lob_arena_get_top_of_book` (NULL, misaligned, misaligned/overlapping outputs, valid read)
#[kani::proof]
#[kani::unwind(2)]
fn kani_c_abi_05_lob_arena_get_top_of_book_guards() {
    let mut bp = 0u32;
    let mut bv = 0u32;
    let mut ap = 0u32;
    let mut av = 0u32;
    let case: u8 = kani::any();
    unsafe {
        match case {
            0 => assert_eq!(lob_arena_get_top_of_book(ptr::null(), &mut bp, &mut bv, &mut ap, &mut av), -1),
            1 => assert_eq!(lob_arena_get_top_of_book(misaligned_arena_ptr(), &mut bp, &mut bv, &mut ap, &mut av), -1),
            2 => {
                let bad_u32 = (FAKE_ALIGNED_BASE + ARENA_SIZE_BYTES + 1) as *mut u32;
                assert_eq!(lob_arena_get_top_of_book(aligned_fake_arena_ptr(), bad_u32, ptr::null_mut(), ptr::null_mut(), ptr::null_mut()), -1);
            }
            3 => {
                let off: usize = kani::any();
                kani::assume(off < ARENA_SIZE_BYTES && off % 4 == 0);
                let overlap = (FAKE_ALIGNED_BASE + off) as *mut u32;
                assert_eq!(lob_arena_get_top_of_book(aligned_fake_arena_ptr(), overlap, ptr::null_mut(), ptr::null_mut(), ptr::null_mut()), -1);
            }
            4 => {
                assert_eq!(lob_arena_get_top_of_book(kani_arena_ptr(), &mut bp, &mut bv, &mut ap, &mut av), 0);
                assert_eq!((bp, bv, ap, av), (0, 0, 0, 0));
            }
            _ => {}
        }
    }
}

/// Symbol 6: `lob_arena_get_micro_price` (NULL, misaligned, valid empty -> 0.0f)
#[kani::proof]
#[kani::unwind(2)]
fn kani_c_abi_06_lob_arena_get_micro_price_guards() {
    let case: u8 = kani::any();
    unsafe {
        match case {
            0 => assert_eq!(lob_arena_get_micro_price(ptr::null()), 0.0f32),
            1 => assert_eq!(lob_arena_get_micro_price(misaligned_arena_ptr()), 0.0f32),
            2 => assert_eq!(lob_arena_get_micro_price(kani_arena_ptr()), 0.0f32),
            _ => {}
        }
    }
}

/// Symbol 7: `lob_arena_get_mid_price` (NULL, misaligned, valid empty -> 0.0f)
#[kani::proof]
#[kani::unwind(2)]
fn kani_c_abi_07_lob_arena_get_mid_price_guards() {
    let case: u8 = kani::any();
    unsafe {
        match case {
            0 => assert_eq!(lob_arena_get_mid_price(ptr::null()), 0.0f32),
            1 => assert_eq!(lob_arena_get_mid_price(misaligned_arena_ptr()), 0.0f32),
            2 => assert_eq!(lob_arena_get_mid_price(kani_arena_ptr()), 0.0f32),
            _ => {}
        }
    }
}

/// Symbol 8: `lob_arena_get_ofi` (NULL, misaligned, misaligned/overlapping outputs, valid read)
#[kani::proof]
#[kani::unwind(2)]
fn kani_c_abi_08_lob_arena_get_ofi_guards() {
    let mut raw = 0.0f64;
    let mut pur = 0.0f64;
    let case: u8 = kani::any();
    unsafe {
        match case {
            0 => assert_eq!(lob_arena_get_ofi(ptr::null(), &mut raw, &mut pur), -1),
            1 => assert_eq!(lob_arena_get_ofi(misaligned_arena_ptr(), &mut raw, &mut pur), -1),
            2 => {
                let bad_f64 = (FAKE_ALIGNED_BASE + ARENA_SIZE_BYTES + 4) as *mut f64;
                assert_eq!(lob_arena_get_ofi(aligned_fake_arena_ptr(), bad_f64, ptr::null_mut()), -1);
            }
            3 => {
                let off: usize = kani::any();
                kani::assume(off < ARENA_SIZE_BYTES && off % 8 == 0);
                let overlap = (FAKE_ALIGNED_BASE + off) as *mut f64;
                assert_eq!(lob_arena_get_ofi(aligned_fake_arena_ptr(), overlap, ptr::null_mut()), -1);
            }
            4 => assert_eq!(lob_arena_get_ofi(kani_arena_ptr(), &mut raw, &mut pur), 0),
            _ => {}
        }
    }
}

/// Symbol 9a: `lob_arena_step_morse_gate` (NULL + misaligned pointer)
#[kani::proof]
#[kani::unwind(1)]
fn kani_c_abi_09a_lob_arena_step_morse_gate_ptr_guards() {
    assert_ne!((misaligned_arena_ptr() as usize) % 64, 0);
    unsafe {
        if kani::any() {
            assert_eq!(lob_arena_step_morse_gate(ptr::null_mut(), 100.0, 1000), -1);
        } else {
            let bad_p = (kani_arena_ptr() as *mut u8).add(1) as *mut LOBStateArena;
            assert_eq!(lob_arena_step_morse_gate(bad_p, 100.0, 1000), -1);
        }
    }
}

/// Symbol 9b: `lob_arena_step_morse_gate` (NaN, +Inf, -Inf mid_price on valid aligned arena)
#[kani::proof]
#[kani::unwind(1)]
fn kani_c_abi_09b_lob_arena_step_morse_gate_nonfinite_guards() {
    let mp = match kani::any::<u8>() & 3 {
        0 => f32::NAN,
        1 => f32::INFINITY,
        2 => f32::NEG_INFINITY,
        _ => f32::from_bits(0x7fc0_0001),
    };
    unsafe {
        assert_eq!(lob_arena_step_morse_gate(kani_arena_ptr(), mp, 1000), -1);
    }
}

/// Symbol 10: `lob_arena_evaluate_triad` (NULL, misaligned, NaN/±Inf eta, overlapping drift_out)
#[kani::proof]
#[kani::unwind(1)]
fn kani_c_abi_10_lob_arena_evaluate_triad_guards() {
    assert_ne!((misaligned_arena_ptr() as usize) % 64, 0);
    let mut drift = 0.0f32;
    let case: u8 = kani::any();
    unsafe {
        match case {
            0 => assert_eq!(lob_arena_evaluate_triad(ptr::null_mut(), 0.01, &mut drift), -1),
            1 => assert_eq!(lob_arena_evaluate_triad((FAKE_ALIGNED_BASE + 1) as *mut LOBStateArena, 0.01, &mut drift), -1),
            2 => assert_eq!(lob_arena_evaluate_triad((FAKE_ALIGNED_BASE + 63) as *mut LOBStateArena, 0.01, &mut drift), -1),
            3 => assert_eq!(lob_arena_evaluate_triad(aligned_fake_arena_ptr(), f32::NAN, &mut drift), -1),
            4 => assert_eq!(lob_arena_evaluate_triad(aligned_fake_arena_ptr(), f32::INFINITY, &mut drift), -1),
            5 => assert_eq!(lob_arena_evaluate_triad(aligned_fake_arena_ptr(), f32::NEG_INFINITY, &mut drift), -1),
            6 => {
                let overlap = (FAKE_ALIGNED_BASE + 64) as *mut f32;
                assert_eq!(lob_arena_evaluate_triad(aligned_fake_arena_ptr(), 0.01, overlap), -1);
            }
            _ => {}
        }
    }
}

/// Symbol 11: `lob_inv_normal_cdf_f32` (NaN, ±Inf, finite -> zero UB)
#[kani::proof]
#[kani::unwind(8)]
fn kani_c_abi_11_lob_inv_normal_cdf_f32_total() {
    assert!(lob_inv_normal_cdf_f32(f32::NAN).is_nan());
    assert!(lob_inv_normal_cdf_f32(f32::INFINITY).is_finite());
    assert!(lob_inv_normal_cdf_f32(f32::NEG_INFINITY).is_finite());
    assert!(lob_inv_normal_cdf_f32(0.5).is_finite());
}

/// Symbol 12: `lob_arena_process_ticks_batch` (NULL, misaligned, count==0, null arrays, overlap, overflow)
#[kani::proof]
#[kani::unwind(2)]
fn kani_c_abi_12_lob_arena_process_ticks_batch_guards() {
    let actions = [ACTION_ADD];
    let order_ids = [1u64];
    let sides = [SIDE_BID];
    let prices = [10_000u32];
    let volumes = [10u32];
    let ts = [1u64];
    let case: u8 = kani::any();
    unsafe {
        match case {
            0 => assert_eq!(lob_arena_process_ticks_batch(ptr::null_mut(), actions.as_ptr(), order_ids.as_ptr(), sides.as_ptr(), prices.as_ptr(), volumes.as_ptr(), ts.as_ptr(), 1), -1),
            1 => assert_eq!(lob_arena_process_ticks_batch(misaligned_arena_ptr(), actions.as_ptr(), order_ids.as_ptr(), sides.as_ptr(), prices.as_ptr(), volumes.as_ptr(), ts.as_ptr(), 1), -1),
            2 => assert_eq!(lob_arena_process_ticks_batch(aligned_fake_arena_ptr(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), 0), 0),
            3 => assert_eq!(lob_arena_process_ticks_batch(aligned_fake_arena_ptr(), ptr::null(), order_ids.as_ptr(), sides.as_ptr(), prices.as_ptr(), volumes.as_ptr(), ts.as_ptr(), 1), -1),
            4 => {
                let overlap = (FAKE_ALIGNED_BASE + 128) as *const u8;
                assert_eq!(lob_arena_process_ticks_batch(aligned_fake_arena_ptr(), overlap, order_ids.as_ptr(), sides.as_ptr(), prices.as_ptr(), volumes.as_ptr(), ts.as_ptr(), 1), -1);
            }
            5 => assert_eq!(lob_arena_process_ticks_batch(aligned_fake_arena_ptr(), actions.as_ptr(), order_ids.as_ptr(), sides.as_ptr(), prices.as_ptr(), volumes.as_ptr(), ts.as_ptr(), usize::MAX), -1),
            _ => {}
        }
    }
}

/// Symbol 13: `lob_arena_set_morse_params` (NULL, misaligned, symbolic negative/NaN/±Inf params)
#[kani::proof]
#[kani::unwind(2)]
fn kani_c_abi_13_lob_arena_set_morse_params_guards() {
    let var: f32 = kani::any();
    let chi2: f32 = kani::any();
    let tau: u64 = kani::any();
    let case: u8 = kani::any();
    unsafe {
        match case {
            0 => assert_eq!(lob_arena_set_morse_params(ptr::null_mut(), var, chi2, tau), -1),
            1 => assert_eq!(lob_arena_set_morse_params(misaligned_arena_ptr(), var, chi2, tau), -1),
            2 => {
                kani::assume(!var.is_finite() || var < 0.0 || !chi2.is_finite() || chi2 < 0.0);
                assert_eq!(lob_arena_set_morse_params(kani_arena_ptr(), var, chi2, tau), -1);
            }
            _ => {}
        }
    }
}

/// Symbol 14: `lob_arena_set_triad_params` (NULL, misaligned, overlapping buffers, out-of-range num_venues)
#[kani::proof]
#[kani::unwind(2)]
fn kani_c_abi_14_lob_arena_set_triad_params_guards() {
    let nv: u64 = kani::any();
    let case: u8 = kani::any();
    unsafe {
        match case {
            0 => assert_eq!(lob_arena_set_triad_params(ptr::null_mut(), ptr::null(), ptr::null(), ptr::null(), nv), -1),
            1 => assert_eq!(lob_arena_set_triad_params(misaligned_arena_ptr(), ptr::null(), ptr::null(), ptr::null(), nv), -1),
            2 => {
                let overlap = (FAKE_ALIGNED_BASE + 64) as *const f32;
                assert_eq!(lob_arena_set_triad_params(aligned_fake_arena_ptr(), ptr::null(), overlap, ptr::null(), 4), -1);
            }
            3 => {
                kani::assume(nv == 1 || nv > MAX_CHANNELS as u64);
                assert_eq!(lob_arena_set_triad_params(kani_arena_ptr(), ptr::null(), ptr::null(), ptr::null(), nv), -1);
            }
            _ => {}
        }
    }
}

/// Symbol 15: `lob_arena_get_triad_state` (NULL, misaligned, overlapping outputs, valid read)
#[kani::proof]
#[kani::unwind(10)]
fn kani_c_abi_15_lob_arena_get_triad_state_guards() {
    let mut vs = [0.0f32; MAX_CHANNELS];
    let mut nv = 0u64;
    let case: u8 = kani::any();
    unsafe {
        match case {
            0 => assert_eq!(lob_arena_get_triad_state(ptr::null(), vs.as_mut_ptr(), &mut nv), -1),
            1 => assert_eq!(lob_arena_get_triad_state(misaligned_arena_ptr(), vs.as_mut_ptr(), &mut nv), -1),
            2 => {
                let off: usize = kani::any();
                kani::assume(off < ARENA_SIZE_BYTES && off % 4 == 0);
                let overlap = (FAKE_ALIGNED_BASE + off) as *mut f32;
                assert_eq!(lob_arena_get_triad_state(aligned_fake_arena_ptr(), overlap, ptr::null_mut()), -1);
            }
            3 => {
                assert_eq!(lob_arena_get_triad_state(kani_arena_ptr(), vs.as_mut_ptr(), &mut nv), 0);
                assert_eq!(nv, 2);
            }
            _ => {}
        }
    }
}

/// Symbol 16: `lob_arena_get_level_order_count` (NULL, misaligned, invalid side > 1, valid empty book)
#[kani::proof]
#[kani::unwind(2)]
fn kani_c_abi_16_lob_arena_get_level_order_count_guards() {
    let side: u8 = kani::any();
    let price: u32 = kani::any();
    let case: u8 = kani::any();
    unsafe {
        match case {
            0 => assert_eq!(lob_arena_get_level_order_count(ptr::null(), side, price), -1),
            1 => assert_eq!(lob_arena_get_level_order_count(misaligned_arena_ptr(), side, price), -1),
            2 => {
                let expected = if side > SIDE_ASK { -1 } else { 0 };
                assert_eq!(lob_arena_get_level_order_count(kani_arena_ptr(), side, price), expected);
            }
            _ => {}
        }
    }
}

/// Symbol 17: `lob_arena_get_telemetry` (NULL, misaligned, overlapping outputs, valid read)
#[kani::proof]
#[kani::unwind(2)]
fn kani_c_abi_17_lob_arena_get_telemetry_guards() {
    let mut a = 0u64;
    let mut b = 0u64;
    let mut c = 0u64;
    let mut d = 0u64;
    let mut e = 0u64;
    let mut f = 0u16;
    let case: u8 = kani::any();
    unsafe {
        match case {
            0 => assert_eq!(lob_arena_get_telemetry(ptr::null(), &mut a, &mut b, &mut c, &mut d, &mut e, &mut f), -1),
            1 => assert_eq!(lob_arena_get_telemetry(misaligned_arena_ptr(), &mut a, &mut b, &mut c, &mut d, &mut e, &mut f), -1),
            2 => {
                let off8: usize = kani::any();
                kani::assume(off8 < ARENA_SIZE_BYTES && off8 % 8 == 0);
                let overlap = (FAKE_ALIGNED_BASE + off8) as *mut u64;
                assert_eq!(lob_arena_get_telemetry(aligned_fake_arena_ptr(), overlap, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut()), -1);
            }
            3 => {
                assert_eq!(lob_arena_get_telemetry(kani_arena_ptr(), &mut a, &mut b, &mut c, &mut d, &mut e, &mut f), 0);
                assert_eq!((a, b, c, d, e, f), (0, 0, 0, 0, 0, 0));
            }
            _ => {}
        }
    }
}
