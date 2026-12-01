"""64-byte aligned C-ABI ctypes bridge to lob_triad_rs (#![no_std] Rust Quad-SIMD kernel)."""

from __future__ import annotations

import ctypes
import math
import os
import platform
from pathlib import Path
from typing import Optional, Tuple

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
        return lib_path, lib
    except Exception:
        return None, None


_LIB_PATH, _LIB = _load_library()


def is_rust_available() -> bool:
    """Return whether the compiled Rust library is loaded."""
    return _LIB is not None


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
