# lob-triad: Zero-Weight Level-3 Limit Order Book & Microstructure Tomography Engine

[![CI](https://github.com/sneed-and-feed/lob-triad/actions/workflows/ci.yml/badge.svg)](https://github.com/sneed-and-feed/lob-triad/actions/workflows/ci.yml)
[![Rust Kernel](https://img.shields.io/badge/rust-%23!%5Bno__std%5D%20Quad--SIMD-brightgreen.svg)](rust/lob_triad_rs)
[![Verus + Kani](https://img.shields.io/badge/Verus_66_Verified_%7C_Kani_18%2F18_(17_C--ABI)-00c853.svg?style=flat-square)](rust/lob_verus)
[![C11 Header](https://img.shields.io/badge/C99%2FC11%2FC%2B%2B17-lob__triad.h-blue.svg)](rust/lob_triad_rs/include/lob_triad.h)
[![Python Tests](https://img.shields.io/badge/pytest-15%2F15%20pass-brightgreen.svg)](tests/test_lob_triad.py)
[![SRAM Footprint](https://img.shields.io/badge/sram-254%20KB%20%2F%20%3C1.5%20MB-blue.svg)](results/lob_triad_evaluation_summary.json)
[![Lean 4.36 Verified](https://img.shields.io/badge/lean_4.36-26_theorems_%7C_0_sorry-success.svg)](formalization/OcclusionTriad.lean)
[![License: CC0-1.0](https://img.shields.io/badge/License-CC0--1.0-lightgrey.svg)](LICENSE)

**`lob-triad`** is the quantitative market microstructure and Level-3 Limit Order Book (LOB) tomography spoke of [**Project DarkSnail**](https://github.com/sneed-and-feed/projectdarksnail). It features an allocation-free `#![no_std]` Rust Quad-SIMD kernel (`LOBStateArena`) backed by **Lean 4.36** (`0 sorry`, `0` warnings), **Verus** unbounded order-pool & tombstone invariants (`rust/lob_verus`, `66 verified, 0 errors` + compiled churn parity), **Kani CBMC** C-ABI verification (`18/18` harnesses covering all `17/17` exported C-ABI symbols), Tier 1 Rust assurance (`#![forbid(unsafe_code)]` `src/safe_core.rs`, isolated `src/simd.rs`, thin defensive C-ABI shims in `src/lib.rs`, `14` unit + `12` Lean-theorem PBT tests, `26/26` Miri `0` UB, `6/6` mutation kill rate), an ANSI C99/C11/C++17 header (`rust/lob_triad_rs/include/lob_triad.h`), a 64-byte aligned zero-copy C-ABI bridge, a Python evaluation harness, and a self-contained single-file WebGL2 order-book reconstruction studio (`studio/lob_triad_portable_studio.html`) operating inside a `254,720 B < 1.5 MB` L2 SRAM footprint.

- **Repository**: [https://github.com/sneed-and-feed/lob-triad](https://github.com/sneed-and-feed/lob-triad)
- **Machine-Checked Foundations**: [`formalization/OcclusionTriad.lean`](formalization/OcclusionTriad.lean) (Lean `v4.36.0`, `26` theorems, `0 sorry`) + [`rust/lob_verus`](rust/lob_verus) (Verus `66 verified, 0 errors`)
- **ANSI C99/C11/C++17 Header**: [`rust/lob_triad_rs/include/lob_triad.h`](rust/lob_triad_rs/include/lob_triad.h) (`17` exported C-ABI symbols, `100%` Kani CBMC verified)
- **Architecture Specification**: [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)

---

## 1. Architectural Highlights

1. **Static L2 SRAM Arena (`254,720 B < 1.5 MB`, 64-Byte Cache-Line Aligned, `0` Dynamic Allocations)**:
   - `LOBStateArena` is fixed at `254,720 B` (`3,980` cache lines, `16.19%` of the `1,572,864 B` / `1.5 MB` L2 SRAM ceiling, statically asserted via `assert!(size_of::<LOBStateArena>() == 254_720);` and C11 `_Static_assert`, ABI-identical across 32-bit and 64-bit targets) and operates in `#![no_std]` Rust with zero heap allocations (`0` imported heap allocators in PE/ELF/Mach-O audit).
   - Sustains **`> 48,000` ticks/sec** via Python FFI (`48,911` ticks/sec in the canonical evaluation sweep, `> 4.8x` above the `10,000` ticks/sec target) and achieves a **`0.00796%` LLd miss rate** (`3,980` compulsory misses, `0` capacity evictions) in a 50M-reference cache simulation against Broadcom BCM2712 geometry (not measured on physical Raspberry Pi 5 hardware).
2. **Tier 1 Rust Architecture, Quad-SIMD Execution & ANSI C99/C11/C++17 ABI**:
   - Separates `rust/lob_triad_rs` into a `#![forbid(unsafe_code)]` pure safe-Rust operator core (`src/safe_core.rs`), isolated Quad-SIMD leaves (`src/simd.rs`), and a thin defensive C-ABI shell (`src/lib.rs`), verified with `11` unit + `12` theorem-driven PBT invariants (`tests/pbt_invariants.rs`), Miri `0` UB, `6/6` (`100%`) mutation audit kill rate, and a parallel `rust-miri-and-pbt` CI job in `.github/workflows/ci.yml`.
   - Compiles cleanly across `x86_64` (AVX2+FMA / SSE2), `aarch64` (NEON on Linux & Apple Silicon), and `wasm32-unknown-unknown` (scalar & `simd128`) with `0` Clippy warnings under `-D warnings`.
   - Exposes `10` C-ABI symbols declared in [`rust/lob_triad_rs/include/lob_triad.h`](rust/lob_triad_rs/include/lob_triad.h) (`gcc -std=c99`, `gcc -std=c11`, `g++ -std=c++17` `-Wall -Wextra -Wpedantic -Werror` verified) with 64-byte alignment, null, side/action, and NaN/Inf guards.
3. **`TemporalClockContentSplitter` — Quote Flicker Quarantine** — $(\mathcal H_{\text{clock}} \oplus \mathcal H_{\text{nope}})$:
   - Decomposes discrete Level-3 order book flux into orthogonal subspaces: $\mathcal H_{\text{clock}}$ (`clock_mask`) quarantines symmetric high-frequency cancel-replace quote flicker (`F_{t+1} = F_{t-k}` with zero execution sink $\sigma = 0$), while `nope_mask` retains irreversible liquidity flow and trade executions ($\sigma \neq 0$).
4. **Non-Local Causal Factorization — Active Execution Graph vs. Passive Layering Manifold**:
   - Factors the Level-3 event stream into the active causal execution graph $\mathcal G_{\text{act}}$ and the passive quote layering manifold (`Omega_reg`), computing purified Order Flow Imbalance (`OFI_purified = +19,800.0` vs. spoof-polluted `OFI_raw = -20,000.0`) completely stripped of high-frequency pinging.
5. **3-Point `DiscreteMorseImpulseGate` & Quantile Pullback (`step_maneuver` vs. `glint_rejected`)**:
   - Grounded in Theorem 7d (`morseImpulse_iff_strict_extremum`), evaluates the 3-point discrete Morse critical-point product $I_{\text{Morse}}(v_t) = \Delta_- v_t \cdot \Delta_+ v_t > 0$ paired with a 1-sample `pending_impulse` causal deferral state and Peter Acklam's rational approximation for the inverse standard Gaussian CDF pullback $\Phi^{-1}(\Delta t)$.
   - Deterministically rejects **`100.0%` (`20/20` per canonical pass) of 1-tick bad-packet glitches** (`glint_rejected`) while detecting **`100.0%` (`5/5` per canonical pass) of structural flash-crash liquidity sweeps** (`step_maneuver`).
6. **Skew-Symmetric Triad Tie-Breaker Across Correlated Venues** — $(\mathfrak{so}(C) \to \mathrm{SO}(C))$:
   - Resolves cross-asset and multi-venue lead-lag parity ties via the bilinear skew-symmetric tensor operator $B_{W, k}(u, v)$ and Cayley rotor update $R \in \mathrm{SO}(C)$ with **`0.000e+00` (`4.441e-16` float64) spherical radial drift**.
7. **Single-File Zero-Install WebGL2 L3 Reconstruction Studio (`studio/lob_triad_portable_studio.html`)**:
   - Self-contained client-side HTML5/WebGL2 workstation (`42,615 B`, zero external CDN dependencies) featuring High-DPI `devicePixelRatio` scaling, responsive `@media` layout, Pointer Events pan/zoom, keyboard shortcuts, ANSI C11 header export, and live Morse/OFI telemetry.

---

## 2. Mathematical Formulations

### 2.1 Discrete Continuity & Quote Flicker Splitting ($\mathcal H_{\text{clock}} \oplus \mathcal H_{\text{nope}}$)

For discrete price level $p$ and tick $t$, Level-3 quote density and order-flow flux satisfy the discrete continuity law:

```math
\Delta_t \rho_v(p, t) + \nabla \cdot J_v(p, t) = \sigma(p, t)
```

where $\sigma(p, t)$ denotes the irreversible trade execution sink. When predatory or market-making algorithms emit rapid symmetric cancel-replace cycles within the flicker horizon:

```math
F_{t+1}(p) = F_{t-k}(p) \quad \text{with} \quad \sigma(p, t) = 0
```

`TemporalClockContentSplitter` isolates the zero-sink cyclic component into $\mathcal H_{\text{clock}}$ (`clock_mask`), preventing ephemeral spoofing pings from corrupting Cont-Stoikov micro-price estimation.

### 2.2 Non-Local Causal Factorization — $(\mathcal G_{\text{act}} \text{ vs. } \Omega_{\text{reg}})$

Let the Level-3 event stream be partitioned into the active execution subgraph (`G_act`, events causally coupled to trade executions or sustained net depth accumulation) and the passive layering manifold (`Omega_reg`, ephemeral quote insertions cancelled before execution). Standard raw Order Flow Imbalance ($O_{\text{raw}}$) accumulates all top-of-book changes:

```math
O_{\text{raw}}(t) = \sum_{\tau \le t} \left(\Delta V_{\text{bid}}(\tau) - \Delta V_{\text{ask}}(\tau)\right)
```

Projecting onto `G_act` by annihilating events flagged in `clock_mask` yields the purified Order Flow Imbalance ($O_{\text{purified}}$):

```math
O_{\text{purified}}(t) = \sum_{\tau \le t} \mathbb I\left(e_\tau \in \mathcal G_{\text{act}}\right) \left(\Delta V_{\text{bid}}(\tau) - \Delta V_{\text{ask}}(\tau)\right)
```

### 2.3 3-Point `DiscreteMorseImpulseGate` & $\Phi^{-1}(\Delta t)$ Innovation Pullback

For mid-price or micro-price series $v_t$, backward and forward one-step innovations are defined as:

```math
\Delta_- v_t = v_t - v_{t-1}, \qquad \Delta_+ v_t = v_t - v_{t+1}
```

```math
I_{\text{Morse}}(v_t) = \Delta_- v_t \cdot \Delta_+ v_t = \left(v_t - v_{t-1}\right)\left(v_t - v_{t+1}\right)
```

By Theorem 7d (`morseImpulse_iff_strict_extremum` in [`formalization/OcclusionTriad.lean`](formalization/OcclusionTriad.lean)):
- **Strict Local Extremum**: $I_{\text{Morse}}(v_t) > 0$ holds if and only if the price point is a strict local extremum (isolated 1-tick spike or trough).
- **Monotonic Step / Liquidity Sweep**: $I_{\text{Morse}}(v_t) \le 0$ holds identically across monotonic liquidity sweeps or sustained price steps.

To account for irregular tick inter-arrival times $\Delta t$, the normalized innovation squared (`NIS`) gate threshold pulls back through the inverse standard normal CDF $\Phi^{-1}$ (evaluated in `#![no_std]` via Acklam's rational approximation):

```math
\tau_{\text{gate}}(\Delta t) = \chi^2_{\text{ref}} \cdot \max\left(0.5,\, \Phi^{-1}\left(1 - \frac{\Delta t}{2 \tau_{\text{ref}}}\right)\right)
```

When the instantaneous innovation exceeds $\tau_{\text{gate}}(\Delta t)$, the gate enters a 1-sample causal deferral state (`PENDING_IMPULSE`). Upon observing the next price sample:
- If $\lvert v_{t+1} - v_{t-1} \rvert \le \epsilon$ and the Morse product is positive (`I_Morse > 0`), the tick is rejected as an isolated feed glitch (`GLINT_REJECTED`).
- If $\lvert v_{t+1} - v_t \rvert \le \epsilon$ or the post-step deviation exceeds $\epsilon$, the transition is accepted as a true structural liquidity vacuum (`STEP_MANEUVER`).

### 2.4 Skew-Symmetric Triad Tie-Breaker & Cayley Rotor in $\mathfrak{so}(C)$

For $C$ correlated venue state vectors $v \in S^{C-1}$ ($\lVert v \rVert_2 = 1$) and market regime vector $u \in \mathbb R^C$, the bilinear triad operator is:

```math
B_{W, k}(u, v) = \sum_{j=1}^C M_{k, j} v_j, \qquad M_{k, j} = \sum_{i=1}^C u_i \left(W_{i, j, k} - W_{i, k, j}\right) \in \mathfrak{so}(C)
```

Because $M^\top = -M$, the tangent update is strictly orthogonal to $v$ ($\langle v, M v \rangle = 0$), and the Cayley rotor update:

```math
R = \left(I_C - \frac{\eta}{2} M\right)^{-1} \left(I_C + \frac{\eta}{2} M\right) \in \mathrm{SO}(C)
```

breaks symmetric multi-venue lead-lag ties while preserving the exact spherical norm:

```math
\lVert R v \rVert_2^2 = \lVert v \rVert_2^2 \quad \left(\text{exact } 0.000\text{e}+00 \text{ spherical drift}\right)
```

---

## 3. Verified Benchmark Telemetry

Results recorded in [`results/lob_triad_evaluation_summary.json`](results/lob_triad_evaluation_summary.json) and [`results/bcm2712_cache_receipts.json`](results/bcm2712_cache_receipts.json):

| Metric | Measured Value | Acceptance Threshold | Status |
| :--- | :--- | :--- | :--- |
| `LOBStateArena` SRAM Footprint | `254,720 B` (`3,980` lines, `16.19%` of budget) | $\le 1,572,864\text{ B}$ (`1.5 MB` L2 SRAM) | PASS |
| Arena Alignment & Allocation Policy | `64 B` (`align(64)`), `0` heap allocs (`10/10` C-ABI) | `64 B` aligned, `0` allocators | PASS |
| BCM2712 50M-Reference Cache Simulation LLd Miss | `0.00796%` (`3,980` compulsory misses; simulated, not physical Pi 5) | $< 0.05\%$ | PASS |
| Single-Core L3 Tick Throughput (Python FFI) | `48,911` ticks/sec (`50,000` ticks in `1.0223 s`) | $\ge 10,000\text{ ticks/s}$ | PASS |
| Continuity Quote Flicker Quarantine | `199` flicker events in $\mathcal H_{\text{clock}}$, `1,101` causal | Isolates `F_{t+1} = F_{t-k}` ($\sigma = 0$) | PASS |
| Causal Factorization (`OFI_purified`) | `+19,800.0` purified vs. `-20,000.0` raw (`19,800` spoof filtered) | Strips passive layering $\Omega_{\text{reg}}$ | PASS |
| Morse 1-Tick Glitch Rejection (`glint_rejected`) | `100.0%` (`20/20` canonical pass) | `100.0%` glitch rejection | PASS |
| Morse Liquidity Sweep Detection (`step_maneuver`) | `100.0%` (`5/5` canonical pass) | `100.0%` sweep detection | PASS |
| Skew-Symmetric $\mathfrak{so}(C)$ Cayley Rotor Drift | `0.000e+00` (`f32`) / `4.441e-16` (`f64`) | $\le 1.0\text{e}-8$ | PASS |
| Lean 4.36 Formalization (`OcclusionTriad.lean`) | `26` theorems, `0 sorry`, `0` warnings, standard axioms | `0 sorry` | PASS |
| Verus Unbounded Proofs (`rust/lob_verus`) | `66` verified, `0` errors (`4,096`-slot pool + `0xFFFE` tombstone + churn parity) | `0` errors | PASS |
| Kani CBMC C-ABI Verification (`src/kani_c_abi.rs`) | `18 / 18` harnesses PASS covering `17 / 17` (`100%`) exported C-ABI symbols | `0` failures | PASS |
| Automated Test Suites (`cargo test` & `pytest`) | `14 / 14` lib + `12 / 12` PBT Rust + `15 / 15` Python (`TRIAD_REQUIRE_NATIVE=1`) | `100%` pass | PASS |
| Tier 1 Rust Assurance (`Miri` & Mutation Audit) | `26 / 26` Miri `0` UB, `6/6` (`100%`) mutants killed, `#![forbid(unsafe_code)]` safe core | `0` UB, `100%` kill | PASS |

---

## 4. Repository Structure

```text
lob-triad/
├── Cargo.toml                              # Root workspace configuration
├── pyproject.toml                          # PEP 639 Python packaging & CLI entrypoint
├── CITATION.cff                            # Citation metadata
├── LICENSE                                 # CC0 1.0 Universal public domain dedication
├── README.md                               # Publication-grade spoke documentation
├── docs/
│   └── ARCHITECTURE.md                     # Detailed mathematical & systems architecture
├── formalization/
│   ├── lean-toolchain                      # Lean 4 v4.36.0 toolchain pin
│   ├── lakefile.toml                       # Standalone Lake package configuration
│   ├── lake-manifest.json                  # Pinned Mathlib dependency manifest
│   └── OcclusionTriad.lean                 # Lean 4.36 machine-checked proofs (26 theorems, 0 sorry)
├── rust/
│   ├── lob_triad_rs/
│   │   ├── Cargo.toml                      # Zero-runtime-dependency #![no_std] cdylib/rlib/staticlib crate
│   │   ├── include/
│   │   │   └── lob_triad.h                 # ANSI C99/C11/C++17 header (17 C-ABI symbols, 254,720 B assert)
│   │   ├── src/
│   │   │   ├── lib.rs                      # LOBStateArena (254,720 B) & thin defensive C-ABI shell
│   │   │   ├── safe_core.rs                # #![forbid(unsafe_code)] pure safe-Rust LOB/Morse/Triad core
│   │   │   ├── simd.rs                     # Isolated Quad-SIMD leaf kernels (AVX2/SSE2/NEON/WASM128)
│   │   │   └── kani_c_abi.rs               # 18 #[cfg(kani)] CBMC harnesses covering 17/17 C-ABI symbols
│   │   └── tests/
│   │       └── pbt_invariants.rs           # 12 Lean-theorem & C-ABI property tests (Miri 0-UB, 6/6 mutants)
│   └── lob_verus/                          # Standalone #![forbid(unsafe_code)] Verus proofs (66 verified)
├── lob_triad/
│   ├── __init__.py                         # Module exports
│   ├── __main__.py                         # CLI entrypoint
│   ├── py.typed                            # PEP 561 typing marker
│   ├── arena.py                            # 64B-aligned C-ABI ctypes bridge to lob_triad_rs
│   ├── core.py                             # Pure-Python reference implementation
│   ├── splitter.py                         # TemporalClockContentSplitter (H_clock + H_nope)
│   ├── gate.py                             # 3-Point DiscreteMorseImpulseGate & Phi^{-1} pullback
│   ├── triad.py                            # so(C) SkewSymmetricTriadTieBreaker & Cayley rotor
│   ├── studio.py                           # Portable WebGL2 Studio bundler
│   └── cli.py                              # CLI benchmark runner
├── scripts/
│   ├── evaluate_lob_triad.py               # Benchmark sweep & JSON summary generator
│   ├── run_lob_verus.sh                    # Verus unbounded pool/tombstone + compiled churn parity runner
│   ├── verify_bcm2712_arena.py             # Broadcom BCM2712 50M-ref cache sim & binary auditor
│   └── audit_gfm_math.py                   # 22-rule GFM & KaTeX math linter
├── studio/
│   └── lob_triad_portable_studio.html      # Zero-dependency High-DPI WebGL2 L3 studio (42,615 B)
├── tests/
│   └── test_lob_triad.py                   # Pytest parity & validation suite (15 tests)
└── results/
    ├── bcm2712_cache_receipts.json         # 50M-ref BCM2712 cache simulation & binary audit receipts
    └── lob_triad_evaluation_summary.json   # Verified benchmark telemetry receipts
```

---

## 5. Build, Verification & Quickstart

### 1. Formal Proofs (`Lean 4.36`, `Verus`, `Kani CBMC`) & Rust `#![no_std]` Core

```bash
(cd formalization && lake build)
bash scripts/run_lob_verus.sh
cargo kani --manifest-path rust/lob_triad_rs/Cargo.toml
cargo clippy --manifest-path rust/lob_triad_rs/Cargo.toml --release --all-targets -- -D warnings
cargo test --manifest-path rust/lob_triad_rs/Cargo.toml --release
cargo +nightly miri test --manifest-path rust/lob_triad_rs/Cargo.toml --lib
cargo +nightly miri test --manifest-path rust/lob_triad_rs/Cargo.toml --test pbt_invariants
cargo build --manifest-path rust/lob_triad_rs/Cargo.toml --no-default-features --release
cargo check --manifest-path rust/lob_triad_rs/Cargo.toml --target wasm32-unknown-unknown --no-default-features
gcc -std=c11 -Wall -Wextra -Wpedantic -Werror -fsyntax-only -x c rust/lob_triad_rs/include/lob_triad.h
```

### 2. Python Verification Suite, Benchmark & BCM2712 Cache Simulation

```bash
TRIAD_REQUIRE_NATIVE=1 pytest tests/test_lob_triad.py -v
python scripts/evaluate_lob_triad.py --no-write
python scripts/verify_bcm2712_arena.py --no-write
python scripts/audit_gfm_math.py README.md docs/ARCHITECTURE.md
```

### 3. Portable WebGL2 L3 Reconstruction Studio

Open [`studio/lob_triad_portable_studio.html`](studio/lob_triad_portable_studio.html) directly in any modern browser (Chrome, Edge, Firefox, Safari) with zero installation or HTTP server required.

---

## 6. Citation

```bibtex
@software{lob_triad_2026,
  author       = {Cohen, Noah},
  title        = {lob-triad: Zero-Weight Level-3 Limit Order Book and Microstructure Tomography Engine},
  year         = {2026},
  version      = {0.1.2},
  url          = {https://github.com/sneed-and-feed/lob-triad}
}
```

---

## 7. License

Dedicated to the public domain under [CC0 1.0 Universal (`CC0-1.0`)](LICENSE).
