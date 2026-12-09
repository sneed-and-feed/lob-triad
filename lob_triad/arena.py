"""64-byte aligned C-ABI ctypes bridge to lob_triad_rs (#![no_std] Rust Quad-SIMD kernel)."""

from __future__ import annotations

import ctypes
import math
import os
import platform
from pathlib import Path
from typing import Dict, Optional, Tuple

import numpy as np

ARENA_SIZE_BYTES = 254_720
ARENA_MAX_CEILING_BYTES = 1_572_864


def _find_rust_library() -> Optional[str]:
    """Find compiled lob_triad_rs shared library."""
    env_lib = os.environ.get("LOB_TRIAD_LIB")
    if env_lib and os.path.isfile(env_lib):
        return str(Path(env_lib).resolve())

    system = platform.system()
    if system == "Windows":
        lib_name = "lob_triad_rs.dll"
    elif system == "Darwin":
        lib_name = "liblob_triad_rs.dylib"
    else:
        lib_name = "liblob_triad_rs.so"

    current_dir = Path(__file__).resolve().parent
    repo_root = current_dir.parent

    candidate_paths = [
        repo_root / "target" / "release" / lib_name,
        repo_root / "rust" / "lob_triad_rs" / "target" / "release" / lib_name,
        current_dir / lib_name,
        repo_root / "target" / "debug" / lib_name,
        repo_root / "rust" / "lob_triad_rs" / "target" / "debug" / lib_name,
    ]

    cargo_target = os.environ.get("CARGO_TARGET_DIR")
    if cargo_target:
        tdir = Path(cargo_target)
        candidate_paths.insert(0, tdir / "release" / lib_name)
        candidate_paths.append(tdir / "debug" / lib_name)

    for p in candidate_paths:
        if p.is_file():
            return str(p.resolve())

    return None


def _load_library() -> Tuple[Optional[str], Optional[ctypes.CDLL]]:
    lib_path = _find_rust_library()
    if not lib_path:
        return None, None
    try:
        lib = ctypes.CDLL(lib_path)
        lib.lob_arena_size_bytes.argtypes = []
        lib.lob_arena_size_bytes.restype = ctypes.c_size_t
        lib.lob_arena_init.argtypes = [ctypes.c_void_p]
        lib.lob_arena_init.restype = ctypes.c_int32
        lib.lob_arena_reset.argtypes = [ctypes.c_void_p]
        lib.lob_arena_reset.restype = ctypes.c_int32
        lib.lob_arena_process_tick.argtypes = [
            ctypes.c_void_p,
            ctypes.c_uint8,
            ctypes.c_uint64,
            ctypes.c_uint8,
            ctypes.c_uint32,
            ctypes.c_uint32,
            ctypes.c_uint64,
        ]
        lib.lob_arena_process_tick.restype = ctypes.c_int32
        lib.lob_arena_get_top_of_book.argtypes = [
            ctypes.c_void_p,
            ctypes.POINTER(ctypes.c_uint32),
            ctypes.POINTER(ctypes.c_uint32),
            ctypes.POINTER(ctypes.c_uint32),
            ctypes.POINTER(ctypes.c_uint32),
        ]
        lib.lob_arena_get_top_of_book.restype = ctypes.c_int32
        lib.lob_arena_get_micro_price.argtypes = [ctypes.c_void_p]
        lib.lob_arena_get_micro_price.restype = ctypes.c_float
        lib.lob_arena_get_mid_price.argtypes = [ctypes.c_void_p]
        lib.lob_arena_get_mid_price.restype = ctypes.c_float
        lib.lob_arena_get_ofi.argtypes = [
            ctypes.c_void_p,
            ctypes.POINTER(ctypes.c_double),
            ctypes.POINTER(ctypes.c_double),
        ]
        lib.lob_arena_get_ofi.restype = ctypes.c_int32
        lib.lob_arena_step_morse_gate.argtypes = [
            ctypes.c_void_p,
            ctypes.c_float,
            ctypes.c_uint64,
        ]
        lib.lob_arena_step_morse_gate.restype = ctypes.c_int32
        lib.lob_arena_evaluate_triad.argtypes = [
            ctypes.c_void_p,
            ctypes.c_float,
            ctypes.POINTER(ctypes.c_float),
        ]
        lib.lob_arena_evaluate_triad.restype = ctypes.c_int32

        # Extended C-ABI symbols (optional for backwards compatibility with older DLLs)
        if hasattr(lib, "lob_inv_normal_cdf_f32"):
            lib.lob_inv_normal_cdf_f32.argtypes = [ctypes.c_float]
            lib.lob_inv_normal_cdf_f32.restype = ctypes.c_float
        if hasattr(lib, "lob_arena_process_ticks_batch"):
            lib.lob_arena_process_ticks_batch.argtypes = [
                ctypes.c_void_p,
                ctypes.POINTER(ctypes.c_uint8),
                ctypes.POINTER(ctypes.c_uint64),
                ctypes.POINTER(ctypes.c_uint8),
                ctypes.POINTER(ctypes.c_uint32),
                ctypes.POINTER(ctypes.c_uint32),
                ctypes.POINTER(ctypes.c_uint64),
                ctypes.c_size_t,
            ]
            lib.lob_arena_process_ticks_batch.restype = ctypes.c_int32
        if hasattr(lib, "lob_arena_set_morse_params"):
            lib.lob_arena_set_morse_params.argtypes = [
                ctypes.c_void_p,
                ctypes.c_float,
                ctypes.c_float,
                ctypes.c_uint64,
            ]
            lib.lob_arena_set_morse_params.restype = ctypes.c_int32
        if hasattr(lib, "lob_arena_set_triad_params"):
            lib.lob_arena_set_triad_params.argtypes = [
                ctypes.c_void_p,
                ctypes.POINTER(ctypes.c_float),
                ctypes.POINTER(ctypes.c_float),
                ctypes.POINTER(ctypes.c_float),
                ctypes.c_uint64,
            ]
            lib.lob_arena_set_triad_params.restype = ctypes.c_int32
        if hasattr(lib, "lob_arena_get_triad_state"):
            lib.lob_arena_get_triad_state.argtypes = [
                ctypes.c_void_p,
                ctypes.POINTER(ctypes.c_float),
                ctypes.POINTER(ctypes.c_uint64),
            ]
            lib.lob_arena_get_triad_state.restype = ctypes.c_int32
        if hasattr(lib, "lob_arena_get_level_order_count"):
            lib.lob_arena_get_level_order_count.argtypes = [
                ctypes.c_void_p,
                ctypes.c_uint8,
                ctypes.c_uint32,
            ]
            lib.lob_arena_get_level_order_count.restype = ctypes.c_int32
        if hasattr(lib, "lob_arena_get_telemetry"):
            lib.lob_arena_get_telemetry.argtypes = [
                ctypes.c_void_p,
                ctypes.POINTER(ctypes.c_uint64),
                ctypes.POINTER(ctypes.c_uint64),
                ctypes.POINTER(ctypes.c_uint64),
                ctypes.POINTER(ctypes.c_uint64),
                ctypes.POINTER(ctypes.c_uint64),
                ctypes.POINTER(ctypes.c_uint16),
            ]
            lib.lob_arena_get_telemetry.restype = ctypes.c_int32
        return lib_path, lib
    except Exception:
        return None, None


_LIB_PATH, _LIB = _load_library()


def is_rust_available() -> bool:
    """Return whether the compiled Rust library is loaded."""
    return _LIB is not None


def inv_normal_cdf_native(p: float) -> float:
    """Evaluate native Rust Peter Acklam Phi^{-1}(p) in float32."""
    if _LIB is None or not hasattr(_LIB, "lob_inv_normal_cdf_f32"):
        raise RuntimeError("Native symbol lob_inv_normal_cdf_f32 is not available")
    pf = float(p)
    if not math.isfinite(pf):
        raise ValueError(f"p must be finite, got {p!r}")
    return float(_LIB.lob_inv_normal_cdf_f32(ctypes.c_float(pf)))


class RustLOBEngine:
    """64-byte aligned Python ctypes interface to `LOBStateArena` in `lob_triad_rs`."""

    def __init__(self) -> None:
        if _LIB is None:
            raise RuntimeError(
                "Rust shared library (lob_triad_rs) not found or failed to load. "
                "Run `cargo build --release --manifest-path rust/lob_triad_rs/Cargo.toml`."
            )
        self.size_bytes = int(_LIB.lob_arena_size_bytes())
        if self.size_bytes != ARENA_SIZE_BYTES or self.size_bytes > ARENA_MAX_CEILING_BYTES:
            raise RuntimeError(
                f"Unexpected LOBStateArena size {self.size_bytes} (expected {ARENA_SIZE_BYTES})"
            )
        # Allocate raw buffer with 64-byte alignment slack
        self._raw_buffer = (ctypes.c_uint8 * (self.size_bytes + 64))()
        buf_addr = ctypes.addressof(self._raw_buffer)
        aligned_addr = (buf_addr + 63) & ~63
        assert aligned_addr % 64 == 0
        self._arena_ptr = ctypes.c_void_p(aligned_addr)

        res = _LIB.lob_arena_init(self._arena_ptr)
        if res != 0:
            raise RuntimeError(f"lob_arena_init failed with code {res}")

    @property
    def alignment_bytes(self) -> int:
        addr = self._arena_ptr.value
        return 64 if (addr is not None and addr % 64 == 0) else 0

    def reset(self) -> None:
        """Reset arena state in-place."""
        assert _LIB is not None
        rc = _LIB.lob_arena_reset(self._arena_ptr)
        if rc != 0:
            raise RuntimeError(f"lob_arena_reset failed with code {rc}")

    def process_tick(
        self,
        action: int,
        order_id: int,
        side: int,
        price: int,
        volume: int,
        timestamp_ns: int = 0,
    ) -> int:
        """Process an L3 tick event (Add=1, Cancel=2, Replace=3, Execute=4)."""
        assert _LIB is not None
        if action not in (1, 2, 3, 4):
            raise ValueError(f"Invalid action code {action}; expected 1..4")
        if side not in (0, 1):
            raise ValueError(f"Invalid side code {side}; expected 0 (BID) or 1 (ASK)")
        if order_id < 0 or price < 0 or volume < 0 or timestamp_ns < 0:
            raise ValueError("order_id, price, volume, and timestamp_ns must be non-negative")
        return int(
            _LIB.lob_arena_process_tick(
                self._arena_ptr,
                ctypes.c_uint8(action),
                ctypes.c_uint64(order_id),
                ctypes.c_uint8(side),
                ctypes.c_uint32(price),
                ctypes.c_uint32(volume),
                ctypes.c_uint64(timestamp_ns),
            )
        )

    def get_top_of_book(self) -> Tuple[int, int, int, int]:
        """Return (best_bid_price, best_bid_volume, best_ask_price, best_ask_volume)."""
        assert _LIB is not None
        bb_p = ctypes.c_uint32(0)
        bb_v = ctypes.c_uint32(0)
        ba_p = ctypes.c_uint32(0)
        ba_v = ctypes.c_uint32(0)

        rc = _LIB.lob_arena_get_top_of_book(
            self._arena_ptr,
            ctypes.byref(bb_p),
            ctypes.byref(bb_v),
            ctypes.byref(ba_p),
            ctypes.byref(ba_v),
        )
        if rc != 0:
            raise RuntimeError(f"lob_arena_get_top_of_book failed with code {rc}")
        return bb_p.value, bb_v.value, ba_p.value, ba_v.value

    def get_mid_price(self) -> float:
        """Return top-of-book mid price."""
        assert _LIB is not None
        return float(_LIB.lob_arena_get_mid_price(self._arena_ptr))

    def get_micro_price(self) -> float:
        """Return Cont-Stoikov micro-price."""
        assert _LIB is not None
        return float(_LIB.lob_arena_get_micro_price(self._arena_ptr))

    def get_ofi(self) -> Tuple[float, float]:
        """Return cumulative (raw_ofi, purified_ofi)."""
        assert _LIB is not None
        raw = ctypes.c_double(0.0)
        purified = ctypes.c_double(0.0)
        rc = _LIB.lob_arena_get_ofi(self._arena_ptr, ctypes.byref(raw), ctypes.byref(purified))
        if rc != 0:
            raise RuntimeError(f"lob_arena_get_ofi failed with code {rc}")
        return raw.value, purified.value

    def step_morse_gate(self, mid_price: float, delta_t_ns: int) -> int:
        """Evaluate 3-point discrete Morse impulse gate."""
        assert _LIB is not None
        mp = float(mid_price)
        if not math.isfinite(mp):
            raise ValueError(f"mid_price must be finite, got {mid_price!r}")
        if delta_t_ns < 0:
            raise ValueError(f"delta_t_ns must be non-negative, got {delta_t_ns!r}")
        return int(
            _LIB.lob_arena_step_morse_gate(
                self._arena_ptr,
                ctypes.c_float(mp),
                ctypes.c_uint64(delta_t_ns),
            )
        )

    def evaluate_triad(self, eta: float = 0.01) -> float:
        """Evaluate so(C) skew-symmetric triad tie-breaker and return spherical drift."""
        assert _LIB is not None
        eta_f = float(eta)
        if not math.isfinite(eta_f):
            raise ValueError(f"eta must be finite, got {eta!r}")
        drift = ctypes.c_float(0.0)
        rc = _LIB.lob_arena_evaluate_triad(
            self._arena_ptr,
            ctypes.c_float(eta_f),
            ctypes.byref(drift),
        )
        if rc != 0:
            raise RuntimeError(f"lob_arena_evaluate_triad failed with code {rc}")
        return float(drift.value)

    def process_ticks_batch(
        self,
        actions: np.ndarray,
        order_ids: np.ndarray,
        sides: np.ndarray,
        prices: np.ndarray,
        volumes: np.ndarray,
        timestamps_ns: Optional[np.ndarray] = None,
    ) -> int:
        """Process a columnar batch of L3 ticks in a single C-ABI call."""
        assert _LIB is not None
        a_arr = np.ascontiguousarray(actions, dtype=np.uint8)
        o_arr = np.ascontiguousarray(order_ids, dtype=np.uint64)
        s_arr = np.ascontiguousarray(sides, dtype=np.uint8)
        p_arr = np.ascontiguousarray(prices, dtype=np.uint32)
        v_arr = np.ascontiguousarray(volumes, dtype=np.uint32)
        n = int(a_arr.shape[0])
        t_arr = (
            np.zeros(n, dtype=np.uint64)
            if timestamps_ns is None
            else np.ascontiguousarray(timestamps_ns, dtype=np.uint64)
        )
        if not (
            a_arr.ndim == o_arr.ndim == s_arr.ndim == p_arr.ndim == v_arr.ndim == t_arr.ndim == 1
            and len(o_arr) == len(s_arr) == len(p_arr) == len(v_arr) == len(t_arr) == n
        ):
            raise ValueError("All batch tick arrays must be 1D with identical length")
        if n == 0:
            return 0
        rc = int(
            _LIB.lob_arena_process_ticks_batch(
                self._arena_ptr,
                a_arr.ctypes.data_as(ctypes.POINTER(ctypes.c_uint8)),
                o_arr.ctypes.data_as(ctypes.POINTER(ctypes.c_uint64)),
                s_arr.ctypes.data_as(ctypes.POINTER(ctypes.c_uint8)),
                p_arr.ctypes.data_as(ctypes.POINTER(ctypes.c_uint32)),
                v_arr.ctypes.data_as(ctypes.POINTER(ctypes.c_uint32)),
                t_arr.ctypes.data_as(ctypes.POINTER(ctypes.c_uint64)),
                ctypes.c_size_t(n),
            )
        )
        if rc != 0:
            raise ValueError(f"lob_arena_process_ticks_batch rejected batch with code {rc}")
        return rc

    def set_morse_params(
        self,
        *,
        variance: float = 0.0,
        chi2_threshold: float = 0.0,
        tau_ref_ns: int = 0,
    ) -> None:
        """Configure discrete Morse gate parameters (0 leaves field unchanged)."""
        assert _LIB is not None
        vf = float(variance)
        cf = float(chi2_threshold)
        if not math.isfinite(vf) or vf < 0.0:
            raise ValueError(f"variance must be finite and >= 0, got {variance!r}")
        if not math.isfinite(cf) or cf < 0.0:
            raise ValueError(f"chi2_threshold must be finite and >= 0, got {chi2_threshold!r}")
        if tau_ref_ns < 0:
            raise ValueError(f"tau_ref_ns must be >= 0, got {tau_ref_ns!r}")
        rc = int(
            _LIB.lob_arena_set_morse_params(
                self._arena_ptr,
                ctypes.c_float(vf),
                ctypes.c_float(cf),
                ctypes.c_uint64(tau_ref_ns),
            )
        )
        if rc != 0:
            raise RuntimeError(f"lob_arena_set_morse_params failed with code {rc}")

    def set_triad_params(
        self,
        *,
        triad_tensor: Optional[np.ndarray] = None,
        venue_state: Optional[np.ndarray] = None,
        market_regime: Optional[np.ndarray] = None,
        num_venues: int = 0,
    ) -> None:
        """Configure so(C) triad tie-breaker tensor (512), venue_state (8), market_regime (8), num_venues."""
        assert _LIB is not None
        t_ptr = None
        v_ptr = None
        m_ptr = None
        t_c = v_c = m_c = None
        if triad_tensor is not None:
            t_c = np.ascontiguousarray(triad_tensor, dtype=np.float32).ravel()
            if t_c.size != 512 or not np.all(np.isfinite(t_c)):
                raise ValueError("triad_tensor must contain 512 finite float32 elements")
            t_ptr = t_c.ctypes.data_as(ctypes.POINTER(ctypes.c_float))
        if venue_state is not None:
            v_c = np.ascontiguousarray(venue_state, dtype=np.float32).ravel()
            if v_c.size != 8 or not np.all(np.isfinite(v_c)):
                raise ValueError("venue_state must contain 8 finite float32 elements")
            v_ptr = v_c.ctypes.data_as(ctypes.POINTER(ctypes.c_float))
        if market_regime is not None:
            m_c = np.ascontiguousarray(market_regime, dtype=np.float32).ravel()
            if m_c.size != 8 or not np.all(np.isfinite(m_c)):
                raise ValueError("market_regime must contain 8 finite float32 elements")
            m_ptr = m_c.ctypes.data_as(ctypes.POINTER(ctypes.c_float))
        if num_venues != 0 and not (2 <= int(num_venues) <= 8):
            raise ValueError(f"num_venues must be 0 (unchanged) or in 2..8, got {num_venues!r}")
        rc = int(
            _LIB.lob_arena_set_triad_params(
                self._arena_ptr,
                t_ptr,
                v_ptr,
                m_ptr,
                ctypes.c_uint64(int(num_venues)),
            )
        )
        if rc != 0:
            raise RuntimeError(f"lob_arena_set_triad_params failed with code {rc}")

    def get_triad_state(self) -> Tuple[np.ndarray, int]:
        """Return (venue_state[8], num_venues)."""
        assert _LIB is not None
        vs = np.zeros(8, dtype=np.float32)
        nv = ctypes.c_uint64(0)
        rc = int(
            _LIB.lob_arena_get_triad_state(
                self._arena_ptr,
                vs.ctypes.data_as(ctypes.POINTER(ctypes.c_float)),
                ctypes.byref(nv),
            )
        )
        if rc != 0:
            raise RuntimeError(f"lob_arena_get_triad_state failed with code {rc}")
        return vs, int(nv.value)

    def get_level_order_count(self, side: int, price: int) -> int:
        """Return active order count at (side, price)."""
        assert _LIB is not None
        if side not in (0, 1) or price < 0:
            raise ValueError(f"Invalid side={side} or price={price}")
        rc = int(_LIB.lob_arena_get_level_order_count(self._arena_ptr, ctypes.c_uint8(side), ctypes.c_uint32(price)))
        if rc < 0:
            raise RuntimeError(f"lob_arena_get_level_order_count failed with code {rc}")
        return rc

    def get_telemetry(self) -> Dict[str, int]:
        """Return core arena telemetry counters."""
        assert _LIB is not None
        ticks = ctypes.c_uint64(0)
        trades = ctypes.c_uint64(0)
        trade_vol = ctypes.c_uint64(0)
        spoofs = ctypes.c_uint64(0)
        spoof_vol = ctypes.c_uint64(0)
        active = ctypes.c_uint16(0)
        rc = int(
            _LIB.lob_arena_get_telemetry(
                self._arena_ptr,
                ctypes.byref(ticks),
                ctypes.byref(trades),
                ctypes.byref(trade_vol),
                ctypes.byref(spoofs),
                ctypes.byref(spoof_vol),
                ctypes.byref(active),
            )
        )
        if rc != 0:
            raise RuntimeError(f"lob_arena_get_telemetry failed with code {rc}")
        return {
            "ticks_processed": int(ticks.value),
            "trades_count": int(trades.value),
            "total_trades_volume": int(trade_vol.value),
            "spoof_cancels_count": int(spoofs.value),
            "total_spoof_volume": int(spoof_vol.value),
            "active_orders_count": int(active.value),
        }
