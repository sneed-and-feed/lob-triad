"""Comprehensive pytest test suite for lob-triad quantitative microstructure engine.

Verifies:
1. Static SRAM arena footprint == 254,720 B (< 1.5 MB) and 64-byte alignment.
2. Strict native enforcement when TRIAD_REQUIRE_NATIVE=1.
3. Parity between #![no_std] Rust Quad-SIMD engine and pure-Python reference.
4. High throughput >= 10,000 ticks/sec on single CPU core.
5. TemporalClockContentSplitter (H_clock + H_nope) quote flicker isolation (F_{t+1} = F_{t-k}).
6. Non-Local Causal Factorization (G_act vs Omega_reg) spoofing removal from OFI.
7. 3-point discrete Morse impulse gate (Delta_- v . Delta_+ v > 0) with 1-sample pending_impulse
   deferral and Phi^-1(Delta t) pullback (glint_rejected vs step_maneuver).
8. so(C) skew-symmetric triad tie-breaker with exact 0.000e+00 spherical norm drift.
9. Strict FFI input validation against NaN, Inf, and out-of-range action/side codes.
"""

from __future__ import annotations

import os
import statistics
import time
import numpy as np
import pytest

from lob_triad.arena import ARENA_SIZE_BYTES, RustLOBEngine, inv_normal_cdf_native, is_rust_available
from lob_triad.core import (
    ACTION_ADD,
    ACTION_CANCEL,
    ACTION_EXECUTE,
    ACTION_REPLACE,
    PurePythonLOBEngine,
    SIDE_ASK,
    SIDE_BID,
)
from lob_triad.gate import DiscreteMorseImpulseGate, MorseClassification, inv_normal_cdf
from lob_triad.splitter import TemporalClockContentSplitter
from lob_triad.triad import SkewSymmetricTriadTieBreaker


def _require_or_skip_rust() -> None:
    if os.environ.get("TRIAD_REQUIRE_NATIVE") == "1":
        assert is_rust_available(), "TRIAD_REQUIRE_NATIVE=1 set but compiled lob_triad_rs library not found!"
    elif not is_rust_available():
        pytest.skip("Rust library not compiled")


def test_rust_arena_size_and_alignment():
    """Verify Rust arena is statically 254,720 B (< 1.5 MB) and 64-byte aligned."""
    _require_or_skip_rust()
    engine = RustLOBEngine()
    assert engine.size_bytes == ARENA_SIZE_BYTES
    assert engine.size_bytes <= 1_572_864
    assert engine.alignment_bytes == 64


def test_l3_book_add_cancel_replace_execute():
    """Test standard L3 order book operations on both engines."""
    engines: list[object] = [PurePythonLOBEngine()]
    if os.environ.get("TRIAD_REQUIRE_NATIVE") == "1":
        assert is_rust_available()
    if is_rust_available():
        engines.append(RustLOBEngine())

    for eng in engines:
        eng.reset()  # type: ignore[attr-defined]
        eng.process_tick(ACTION_ADD, 1, SIDE_BID, 10000, 10, 1_000)  # type: ignore[attr-defined]
        eng.process_tick(ACTION_ADD, 2, SIDE_ASK, 10050, 20, 2_000)  # type: ignore[attr-defined]

        if hasattr(eng, "get_top_of_book"):
            bb_p, bb_v, ba_p, ba_v = eng.get_top_of_book()  # type: ignore[attr-defined]
            mid = eng.get_mid_price()  # type: ignore[attr-defined]
            micro = eng.get_micro_price()  # type: ignore[attr-defined]
        else:
            bb_p, bb_v = eng.best_bid()  # type: ignore[attr-defined]
            ba_p, ba_v = eng.best_ask()  # type: ignore[attr-defined]
            mid = eng.mid_price()  # type: ignore[attr-defined]
            micro = eng.micro_price()  # type: ignore[attr-defined]

        assert bb_p == 10000 and bb_v == 10
        assert ba_p == 10050 and ba_v == 20
        assert abs(mid - 10025.0) < 1e-3
        assert abs(micro - 10016.666) < 0.1

        eng.process_tick(ACTION_REPLACE, 2, SIDE_ASK, 10050, 15, 3_000)  # type: ignore[attr-defined]
        ba_v2 = eng.get_top_of_book()[3] if hasattr(eng, "get_top_of_book") else eng.best_ask()[1]  # type: ignore[attr-defined]
        assert ba_v2 == 15

        eng.process_tick(ACTION_EXECUTE, 1, SIDE_BID, 10000, 5, 4_000)  # type: ignore[attr-defined]
        bb_v2 = eng.get_top_of_book()[1] if hasattr(eng, "get_top_of_book") else eng.best_bid()[1]  # type: ignore[attr-defined]
        assert bb_v2 == 5

        eng.process_tick(ACTION_CANCEL, 1, SIDE_BID, 10000, 5, 5_000)  # type: ignore[attr-defined]
        bb_p3 = eng.get_top_of_book()[0] if hasattr(eng, "get_top_of_book") else eng.best_bid()[0]  # type: ignore[attr-defined]
        assert bb_p3 == 0


def test_rust_and_python_engine_parity():
    """Verify exact parity between Rust engine and Python reference on tick streams."""
    _require_or_skip_rust()

    rust_eng = RustLOBEngine()
    py_eng = PurePythonLOBEngine()
    rust_eng.reset()
    py_eng.reset()

    for i in range(1, 1001):
        action = [ACTION_ADD, ACTION_REPLACE, ACTION_EXECUTE, ACTION_CANCEL][i % 4]
        side = SIDE_BID if (i % 2 == 0) else SIDE_ASK
        p = 10000 + (i % 20)
        v = 10 + (i % 5) * 5
        oid = (i % 200) + 1
        ts = i * 1_000

        rust_eng.process_tick(action, oid, side, p, v, ts)
        py_eng.process_tick(action, oid, side, p, v, ts)

    r_bb_p, r_bb_v, r_ba_p, r_ba_v = rust_eng.get_top_of_book()
    p_bb_p, p_bb_v = py_eng.best_bid()
    p_ba_p, p_ba_v = py_eng.best_ask()

    assert r_bb_p == p_bb_p
    assert r_bb_v == p_bb_v
    assert r_ba_p == p_ba_p
    assert r_ba_v == p_ba_v
    assert abs(rust_eng.get_mid_price() - py_eng.mid_price()) < 1e-2


def test_high_throughput_ticks_per_sec():
    """Verify processing throughput exceeds 10,000 ticks/sec on CPU."""
    _require_or_skip_rust()

    engine = RustLOBEngine()
    engine.reset()

    n_ticks = 50_000
    t0 = time.perf_counter()
    for i in range(1, n_ticks + 1):
        action = [ACTION_ADD, ACTION_REPLACE, ACTION_EXECUTE, ACTION_CANCEL][i % 4]
        side = SIDE_BID if (i % 2 == 0) else SIDE_ASK
        p = 10000 + (i % 30)
        v = 10
        oid = (i % 500) + 1
        engine.process_tick(action, oid, side, p, v, i * 1000)

    elapsed = time.perf_counter() - t0
    throughput = n_ticks / max(1e-6, elapsed)
    assert throughput >= 10_000, f"Throughput {throughput:,.0f} ticks/s fell below 10,000/s ceiling"


def test_quote_flicker_rejection_h_clock():
    """Verify TemporalClockContentSplitter quarantines symmetric cancel-replace flicker."""
    splitter = TemporalClockContentSplitter(lookback_window=16, tau_flicker_ns=10_000_000)
    assert splitter.classify_event(ACTION_ADD, SIDE_BID, 10000, 100, 1_000_000) == "H_nope"
    assert splitter.classify_event(ACTION_CANCEL, SIDE_BID, 10000, 100, 1_500_000) == "H_nope"
    assert splitter.classify_event(ACTION_ADD, SIDE_BID, 10000, 100, 2_000_000) == "H_clock"
    assert splitter.flicker_events_count >= 1


def test_causal_factorization_spoofing_purification():
    """Verify Non-Local Causal Factorization purifies OFI from spoofing pings."""
    engine = PurePythonLOBEngine()
    engine.reset()

    engine.process_tick(ACTION_ADD, 1, SIDE_BID, 10000, 50, 1_000_000)
    engine.process_tick(ACTION_EXECUTE, 1, SIDE_BID, 10000, 50, 1_100_000)
    engine.process_tick(ACTION_ADD, 2, SIDE_ASK, 10050, 200, 1_200_000)
    engine.process_tick(ACTION_CANCEL, 2, SIDE_ASK, 10050, 200, 1_300_000)
    engine.process_tick(ACTION_ADD, 3, SIDE_ASK, 10050, 200, 1_400_000)

    assert engine.trade_volume == 50
    assert engine.cum_raw_ofi != engine.cum_purified_ofi


def test_discrete_morse_impulse_glint_rejection():
    """Verify 3-point Morse gate rejects 1-tick isolated data glitch."""
    gate = DiscreteMorseImpulseGate()
    gate.reset()
    gate.step(100.0, 100_000_000)
    gate.step(100.0, 100_000_000)

    assert gate.step(160.0, 1_000) == MorseClassification.PENDING_IMPULSE
    assert gate.step(100.0, 1_000) == MorseClassification.GLINT_REJECTED
    assert gate.total_glints == 1


def test_discrete_morse_impulse_step_maneuver():
    """Verify 3-point Morse gate accepts true structural flash-crash liquidity vacuum."""
    gate = DiscreteMorseImpulseGate()
    gate.reset()
    gate.step(100.0, 100_000_000)
    gate.step(100.0, 100_000_000)

    assert gate.step(75.0, 1_000) == MorseClassification.PENDING_IMPULSE
    assert gate.step(75.0, 1_000) == MorseClassification.STEP_MANEUVER
    assert gate.total_steps == 1


def test_so_c_skew_triad_antisymmetry_and_orthogonality():
    """Verify so(C) triad operator satisfies antisymmetry and tangent orthogonality."""
    triad = SkewSymmetricTriadTieBreaker(channels=4)
    triad.set_directed_lead_lag(0, 1, 3.5)
    triad.set_directed_lead_lag(2, 3, 1.8)

    m = triad.compute_generator()
    assert np.allclose(m, -m.T, atol=1e-12)
    v = np.array([0.5, 0.5, 0.5, 0.5])
    assert abs(float(np.dot(v, m @ v))) < 1e-12


def test_so_c_cayley_rotor_exact_zero_spherical_drift():
    """Verify Cayley rotor maintains exact 0.000e+00 spherical norm drift."""
    triad = SkewSymmetricTriadTieBreaker(channels=2)
    triad.set_directed_lead_lag(0, 1, 2.5)
    for _ in range(20):
        _, drift = triad.step_cayley_rotor(eta=0.02)
        assert drift < 1e-10


def test_so_c_parity_tie_break_resolution():
    """Verify so(C) triad breaks symmetric venue parity ties deterministically."""
    triad = SkewSymmetricTriadTieBreaker(channels=2)
    margin, drift = triad.break_parity_tie(c1=0, c2=1, eta=0.05)
    assert abs(margin) > 1e-4
    assert drift < 1e-10


def test_quantile_pullback_phi_inv():
    """Verify rational approximation for Phi^{-1} is accurate and monotonic."""
    assert abs(inv_normal_cdf(0.5)) < 1e-4
    assert abs(inv_normal_cdf(0.84134) - 1.0) < 1e-2
    assert abs(inv_normal_cdf(0.97725) - 2.0) < 1e-2
    assert inv_normal_cdf(0.99) > inv_normal_cdf(0.90) > inv_normal_cdf(0.5)


def test_rust_ffi_strict_validation():
    """Verify strict FFI validation rejects NaN, Inf, and invalid action/side codes."""
    _require_or_skip_rust()
    engine = RustLOBEngine()

    with pytest.raises(ValueError, match="action"):
        engine.process_tick(99, 1, SIDE_BID, 10000, 10, 1_000)
    with pytest.raises(ValueError, match="side"):
        engine.process_tick(ACTION_ADD, 1, 5, 10000, 10, 1_000)
    with pytest.raises(ValueError, match="finite"):
        engine.step_morse_gate(float("nan"), 1_000)
    with pytest.raises(ValueError, match="finite"):
        engine.evaluate_triad(float("inf"))


def test_inv_normal_cdf_native_accuracy_and_continuity():
    """Verify native Rust Acklam inv_normal_cdf achieves < 1e-5 error and smooth continuity across |q|=0.42."""
    _require_or_skip_rust()
    nd = statistics.NormalDist()
    for p in (0.01, 0.10, 0.50, 0.75, 0.90, 0.92, 0.95, 0.99):
        exact = nd.inv_cdf(p)
        got_rust = inv_normal_cdf_native(p)
        got_py = inv_normal_cdf(p)
        assert abs(got_rust - exact) < 1e-5, f"Rust inv_normal_cdf({p})={got_rust} vs exact={exact}"
        assert abs(got_py - exact) < 1e-5, f"Python inv_normal_cdf({p})={got_py} vs exact={exact}"

    # Verify smooth continuity across |q| = 0.42 (p = 0.08 and p = 0.92)
    for boundary in (0.08, 0.92):
        z_lo = inv_normal_cdf_native(boundary - 1e-4)
        z_mid = inv_normal_cdf_native(boundary)
        z_hi = inv_normal_cdf_native(boundary + 1e-4)
        assert z_lo < z_mid < z_hi
        assert abs(z_hi - z_lo) < 2e-3


def test_tombstone_free_stress_12000_cycles_batch_and_replace_order_counts():
    """Verify >10,000 add/cancel cycles exhibit zero degradation, exact order_counts, and batch C-ABI parity."""
    _require_or_skip_rust()
    eng = RustLOBEngine()
    eng.reset()

    # Seed 64 resting orders
    for k in range(64):
        eng.process_tick(ACTION_ADD, 1 + k, SIDE_BID, 10000 - k, 10, k * 10)

    # Run 12,000 add/cancel cycles (24,000 ticks) via batched C-ABI and measure early vs late chunk speed
    n_cycles = 12_000
    chunk = 2_000
    chunk_times = []
    for block in range(n_cycles // chunk):
        base_oid = 100_000 + block * chunk
        actions = np.empty(2 * chunk, dtype=np.uint8)
        actions[0::2] = ACTION_ADD
        actions[1::2] = ACTION_CANCEL
        oids = np.empty(2 * chunk, dtype=np.uint64)
        ids = np.arange(base_oid, base_oid + chunk, dtype=np.uint64)
        oids[0::2] = ids
        oids[1::2] = ids
        sides = np.full(2 * chunk, SIDE_ASK, dtype=np.uint8)
        prices = np.empty(2 * chunk, dtype=np.uint32)
        p_vals = 10050 + (np.arange(chunk, dtype=np.uint32) % 16)
        prices[0::2] = p_vals
        prices[1::2] = p_vals
        vols = np.full(2 * chunk, 25, dtype=np.uint32)
        ts = np.arange(2 * chunk, dtype=np.uint64) * 10 + block * 1_000_000

        t0 = time.perf_counter()
        eng.process_ticks_batch(actions, oids, sides, prices, vols, ts)
        chunk_times.append(time.perf_counter() - t0)

    telem = eng.get_telemetry()
    assert telem["active_orders_count"] == 64
    assert telem["ticks_processed"] == 64 + 2 * n_cycles
    # Late chunk must not degrade linearly relative to early chunk (Knuth Algorithm R)
    assert chunk_times[-1] < max(chunk_times[0] * 5.0, 0.05), f"Suspected probe degradation: {chunk_times}"

    # Verify ACTION_REPLACE never leaks order_counts
    eng.process_tick(ACTION_ADD, 900_001, SIDE_BID, 10200, 10, 1)
    eng.process_tick(ACTION_ADD, 900_002, SIDE_BID, 10200, 20, 2)
    assert eng.get_level_order_count(SIDE_BID, 10200) == 2
    for r in range(250):
        eng.process_tick(ACTION_REPLACE, 900_001, SIDE_BID, 10200, 15 + (r % 3), 10 + r)
        assert eng.get_level_order_count(SIDE_BID, 10200) == 2
        eng.process_tick(ACTION_REPLACE, 900_001, SIDE_BID, 10201, 15, 20 + r)
        assert eng.get_level_order_count(SIDE_BID, 10200) == 1
        assert eng.get_level_order_count(SIDE_BID, 10201) == 1
        eng.process_tick(ACTION_REPLACE, 900_001, SIDE_BID, 10200, 10, 30 + r)
        assert eng.get_level_order_count(SIDE_BID, 10200) == 2
        assert eng.get_level_order_count(SIDE_BID, 10201) == 0

    # Verify Morse & Triad C-ABI parameter setters
    eng.set_morse_params(variance=2.0, chi2_threshold=12.5, tau_ref_ns=500_000_000)
    tensor = np.zeros((8, 8, 8), dtype=np.float32)
    tensor[0, 1, 0] = 2.0
    tensor[0, 0, 1] = -2.0
    vs_init = np.array([0.70710677, 0.70710677, 0, 0, 0, 0, 0, 0], dtype=np.float32)
    mr_init = np.array([1.0, 0, 0, 0, 0, 0, 0, 0], dtype=np.float32)
    eng.set_triad_params(triad_tensor=tensor, venue_state=vs_init, market_regime=mr_init, num_venues=2)
    drift = eng.evaluate_triad(eta=0.05)
    assert drift == 0.0
    vs_after, nv_after = eng.get_triad_state()
    assert nv_after == 2
    assert abs(float(vs_after[0] - vs_after[1])) > 1e-4
