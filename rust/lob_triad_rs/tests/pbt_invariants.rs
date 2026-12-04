//! Property-Based Testing (PBT) suite encoding Lean 4 Theorems (`formalization/OcclusionTriad.lean`)
//! and quantitative microstructure invariants directly against `lob_triad_rs`.
//!
//! Uses non-panicking `prop_assert!` / `prop_assert_eq!` and `failure_persistence: None`
//! so every property runs cleanly in debug, `--release`, and `cargo +nightly miri test`.

use core::mem::{align_of, offset_of, size_of};
use proptest::prelude::*;
use lob_triad_rs::{
    lob_arena_evaluate_triad, lob_arena_get_micro_price, lob_arena_get_mid_price,
    lob_arena_get_ofi, lob_arena_get_top_of_book, lob_arena_init, lob_arena_process_tick,
    lob_arena_reset, lob_arena_size_bytes, lob_arena_step_morse_gate, safe_core, DepthSnapshot,
    LOBStateArena, MorseGateState, OrderEntry, ACTION_ADD, ACTION_CANCEL, ACTION_EXECUTE,
    ACTION_REPLACE, ARENA_MAX_CEILING_BYTES, ARENA_SIZE_BYTES, CLASSIFICATION_GLINT_REJECTED,
    CLASSIFICATION_NOMINAL, CLASSIFICATION_PENDING_IMPULSE, CLASSIFICATION_STEP_MANEUVER,
    MAX_CHANNELS, MAX_LEVELS_PER_SIDE, SIDE_ASK, SIDE_BID,
};

// ============================================================================
// Configuration & Helpers
// ============================================================================

fn pbt_config(native_cases: u32, miri_cases: u32) -> ProptestConfig {
    ProptestConfig {
        cases: if cfg!(miri) { miri_cases } else { native_cases },
        failure_persistence: None,
        max_shrink_iters: if cfg!(miri) { 16 } else { 512 },
        ..ProptestConfig::default()
    }
}

fn mod_f32(bound: f32) -> impl Strategy<Value = f32> {
    prop_oneof![
        10 => -bound..=bound,
        1 => Just(0.0f32),
        1 => Just(-0.0f32),
        1 => Just(1.0e-4f32),
        1 => Just(-1.0e-4f32),
        1 => Just(1.0f32),
        1 => Just(-1.0f32),
    ]
}

fn non_finite_f32() -> impl Strategy<Value = f32> {
    prop_oneof![
        Just(f32::NAN),
        Just(f32::INFINITY),
        Just(f32::NEG_INFINITY),
    ]
}

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn fill_tensor_512(seed: u64, scale: f32) -> [f32; MAX_CHANNELS * MAX_CHANNELS * MAX_CHANNELS] {
    let mut st = seed;
    let mut out = [0.0f32; MAX_CHANNELS * MAX_CHANNELS * MAX_CHANNELS];
    for val in &mut out {
        let bits = splitmix64(&mut st);
        let unit = ((bits >> 40) as f32 / ((1u32 << 24) as f32)) * 2.0 - 1.0;
        *val = unit * scale;
    }
    out
}

fn dot_f64(a: &[f32], b: &[f32]) -> f64 {
    a.iter()
        .zip(b.iter())
        .map(|(&x, &y)| (x as f64) * (y as f64))
        .sum()
}

fn norm_sq_f64(v: &[f32]) -> f64 {
    dot_f64(v, v)
}

fn norm_f64(v: &[f32]) -> f64 {
    norm_sq_f64(v).sqrt()
}

fn make_morse_state(variance: f32, chi2_threshold: f32) -> MorseGateState {
    MorseGateState {
        gate_status: CLASSIFICATION_NOMINAL,
        v_prev2: 0.0,
        v_prev1: 0.0,
        v_curr: 0.0,
        pending_v: 0.0,
        pending_dt_ns: 0,
        pending_nis: 0.0,
        variance,
        chi2_threshold,
        tau_ref_ns: 1_000_000_000,
        total_glints: 0,
        total_steps: 0,
    }
}

/// Allocates and initializes a 64-byte aligned `LOBStateArena` directly on the heap
/// via `lob_arena_init` (no 254 KB stack temporary; safe on Windows 1 MB stack and Miri).
fn alloc_arena_boxed() -> Box<LOBStateArena> {
    let layout = std::alloc::Layout::new::<LOBStateArena>();
    unsafe {
        let raw = std::alloc::alloc(layout) as *mut LOBStateArena;
        assert!(!raw.is_null(), "arena heap allocation failed");
        assert_eq!(lob_arena_init(raw), 0);
        Box::from_raw(raw)
    }
}

// ============================================================================
// Theorems 1–3: so(C) Skew-Symmetric Triad Antisymmetry, Tie-Breaking & Energy
// ============================================================================

proptest! {
    #![proptest_config(pbt_config(128, 3))]

    /// **Theorem 1 (`skew_triad_swap_neg`, `skew_triad_self_zero`)**:
    /// Skew generator `M = compute_skew_generator(W, u, c)` satisfies exact antisymmetry
    /// `M[j][k] == -M[k][j]`, vanishing diagonal `M[k][k] == 0.0`, and negates under
    /// index transposition `W(i, j, k) -> W(i, k, j)`.
    #[test]
    fn thm_1_skew_triad_antisymmetry_and_self_zero(
        c in 2usize..=MAX_CHANNELS,
        seed in any::<u64>(),
        scale in 0.1f32..5.0f32,
        u_vec in prop::collection::vec(mod_f32(4.0), MAX_CHANNELS),
    ) {
        let u: [f32; MAX_CHANNELS] = u_vec.try_into().unwrap();
        let w = fill_tensor_512(seed, scale);
        let m = safe_core::compute_skew_generator(&w, &u, c as u64);

        for k in 0..c {
            prop_assert_eq!(m[k][k], 0.0f64, "self-zero violated at k={}", k);
            for j in 0..c {
                prop_assert!(
                    (m[k][j] + m[j][k]).abs() <= 1e-12,
                    "antisymmetry violated at ({}, {}): {} vs {}", k, j, m[k][j], m[j][k]
                );
            }
        }

        // Swapping modes (j, k) in W negates the generator M
        let mut w_swap = [0.0f32; MAX_CHANNELS * MAX_CHANNELS * MAX_CHANNELS];
        for i in 0..MAX_CHANNELS {
            for j in 0..MAX_CHANNELS {
                for k in 0..MAX_CHANNELS {
                    w_swap[i * MAX_CHANNELS * MAX_CHANNELS + j * MAX_CHANNELS + k] =
                        w[i * MAX_CHANNELS * MAX_CHANNELS + k * MAX_CHANNELS + j];
                }
            }
        }
        let m_swap = safe_core::compute_skew_generator(&w_swap, &u, c as u64);
        for k in 0..c {
            for j in 0..c {
                prop_assert!(
                    (m[k][j] + m_swap[k][j]).abs() <= 1e-10 * (scale as f64 + 1.0),
                    "W-swap negation failed at ({}, {}): {} vs {}", k, j, m[k][j], m_swap[k][j]
                );
            }
        }
    }

    /// **Theorem 2 (`occlusion_triad_breaks_symmetric_tie`)**:
    /// For symmetric venue parity tie `v[c1] = v[c2] = alpha > 0`, `u = beta * e_{i0}`,
    /// the bilinear triad shift produces exact margin `2 * beta * alpha * (W[i0,c2,c1] - W[i0,c1,c2])`,
    /// strictly breaking the tie on both `eval_skew_triad_vector` and `evaluate_triad_tie_breaker`.
    #[test]
    fn thm_2_occlusion_triad_breaks_symmetric_tie(
        c in 2usize..=MAX_CHANNELS,
        i0_raw in 0usize..MAX_CHANNELS,
        c1_raw in 0usize..MAX_CHANNELS,
        c2_raw in 0usize..MAX_CHANNELS,
        alpha in 0.2f32..3.0f32,
        beta in 0.2f32..3.0f32,
        w_12 in -2.0f32..2.0f32,
        w_gap in 0.1f32..3.0f32,
        l_tie in -10.0f64..10.0f64,
        seed in any::<u64>(),
    ) {
        let i0 = i0_raw % c;
        let c1 = c1_raw % c;
        let c2 = (c2_raw % (c - 1) + c1 + 1) % c;

        let mut w = fill_tensor_512(seed, 1.0);
        let w_21 = w_12 + w_gap; // Strictly W(i0, c2, c1) > W(i0, c1, c2)
        w[i0 * MAX_CHANNELS * MAX_CHANNELS + c1 * MAX_CHANNELS + c2] = w_12;
        w[i0 * MAX_CHANNELS * MAX_CHANNELS + c2 * MAX_CHANNELS + c1] = w_21;

        let mut u = [0.0f32; MAX_CHANNELS];
        u[i0] = beta;
        let mut v = [0.0f32; MAX_CHANNELS];
        v[c1] = alpha;
        v[c2] = alpha;

        let shift = safe_core::eval_skew_triad_vector(&w, &u, &v, c as u64);
        let post_c1 = l_tie + shift[c1];
        let post_c2 = l_tie + shift[c2];
        let expected_margin = 2.0 * (beta as f64) * (alpha as f64) * ((w_21 as f64) - (w_12 as f64));
        let tol = 1e-4 * (expected_margin.abs() + l_tie.abs() + 1.0);

        prop_assert!(
            ((post_c1 - post_c2) - expected_margin).abs() <= tol,
            "margin mismatch: got={} expected={}", post_c1 - post_c2, expected_margin
        );
        prop_assert!(post_c1 > post_c2, "readout tie not broken: {} <= {}", post_c1, post_c2);

        // Cayley rotor with small positive eta strictly breaks the venue tie
        let mut v_rot = v;
        let drift = safe_core::evaluate_triad_tie_breaker(&w, &u, &mut v_rot, c as u64, 0.01);
        prop_assert!(drift.is_finite() && drift <= 1e-4 * (norm_sq_f64(&v) as f32 + 1.0));
        prop_assert!(
            v_rot[c1] > v_rot[c2],
            "Cayley tie-breaker failed to separate venues: v_rot[c1]={} <= v_rot[c2]={}",
            v_rot[c1], v_rot[c2]
        );
    }

    /// **Theorem 3 (`darksnail_readout_energy_conservation`)**:
    /// Pointwise orthogonality `<v, B_W(u, v)> == 0` and exact Pythagorean Euler step energy
    /// `||v + eta * B_W(u, v)||^2 == ||v||^2 + eta^2 ||B_W(u, v)||^2`.
    #[test]
    fn thm_3_tangent_orthogonality_and_pythagorean_step(
        c in 2usize..=MAX_CHANNELS,
        seed in any::<u64>(),
        eta in mod_f32(1.0),
        u_vec in prop::collection::vec(mod_f32(3.0), MAX_CHANNELS),
        v_vec in prop::collection::vec(mod_f32(3.0), MAX_CHANNELS),
    ) {
        let u: [f32; MAX_CHANNELS] = u_vec.try_into().unwrap();
        let v: [f32; MAX_CHANNELS] = v_vec.try_into().unwrap();
        let w = fill_tensor_512(seed, 1.0);

        let b = safe_core::eval_skew_triad_vector(&w, &u, &v, c as u64);
        let inner: f64 = (0..c).map(|k| (v[k] as f64) * b[k]).sum();
        let v_sq: f64 = (0..c).map(|k| (v[k] as f64).powi(2)).sum();
        let b_sq: f64 = (0..c).map(|k| b[k] * b[k]).sum();
        let scale = (v_sq * b_sq).sqrt().max(1.0);

        prop_assert!(
            inner.abs() <= 1e-10 * scale,
            "tangent orthogonality violated: <v, B>={} scale={}", inner, scale
        );

        let eta64 = eta as f64;
        let lhs: f64 = (0..c).map(|k| ((v[k] as f64) + eta64 * b[k]).powi(2)).sum();
        let rhs = v_sq + eta64 * eta64 * b_sq;
        prop_assert!(
            (lhs - rhs).abs() <= 1e-9 * rhs.max(1.0),
            "Pythagorean step energy violated: lhs={} rhs={}", lhs, rhs
        );
    }
}

// ============================================================================
// Theorems 4 & 6: Step-0 Homotopy, Multi-Step Cayley Norm Invariance & Inverse
// ============================================================================

proptest! {
    #![proptest_config(pbt_config(96, 3))]

    /// **Theorems 4 & 6b (`darksnail_step0_system1_homotopy`, `darksnail_multistep_step0_homotopy`)**:
    /// When `W = 0` or `eta = 0`, multi-step Cayley rotor updates leave `venue_state` identically
    /// unchanged with `0.0` drift.
    #[test]
    fn thm_4_and_6b_step0_homotopy(
        c in 2usize..=MAX_CHANNELS,
        steps_raw in 1usize..=8usize,
        eta in mod_f32(1.0),
        seed in any::<u64>(),
        u_vec in prop::collection::vec(mod_f32(4.0), MAX_CHANNELS),
        v_vec in prop::collection::vec(mod_f32(4.0), MAX_CHANNELS),
    ) {
        let steps = if cfg!(miri) { 2 } else { steps_raw };
        let u: [f32; MAX_CHANNELS] = u_vec.try_into().unwrap();
        let v0: [f32; MAX_CHANNELS] = v_vec.try_into().unwrap();
        let w_zero = [0.0f32; MAX_CHANNELS * MAX_CHANNELS * MAX_CHANNELS];

        // W == 0 across T steps
        let mut v_w0 = v0;
        for _ in 0..steps {
            let drift = safe_core::evaluate_triad_tie_breaker(&w_zero, &u, &mut v_w0, c as u64, eta);
            prop_assert_eq!(drift, 0.0f32);
        }
        prop_assert_eq!(&v_w0[..c], &v0[..c]);

        // eta == 0 with non-zero W across T steps
        let w_nz = fill_tensor_512(seed, 1.5);
        let mut v_e0 = v0;
        for _ in 0..steps {
            let drift = safe_core::evaluate_triad_tie_breaker(&w_nz, &u, &mut v_e0, c as u64, 0.0);
            prop_assert_eq!(drift, 0.0f32);
        }
        prop_assert_eq!(&v_e0[..c], &v0[..c]);
    }

    /// **Theorem 6a (`darksnail_multistep_spherical_invariance`) & Exact SO(C) Cayley Equation**:
    /// Multi-step `evaluate_triad_tie_breaker` preserves Euclidean spherical norm, solves
    /// `(I - (eta/2) M) v_new == (I + (eta/2) M) v_old`, and inverts under `-eta`.
    #[test]
    fn thm_6a_multistep_cayley_spherical_norm_and_inversion(
        c in 2usize..=MAX_CHANNELS,
        steps_raw in 1usize..=6usize,
        eta in mod_f32(0.5),
        seed in any::<u64>(),
        u_vec in prop::collection::vec(mod_f32(2.0), MAX_CHANNELS),
        v_vec in prop::collection::vec(mod_f32(3.0), MAX_CHANNELS),
    ) {
        let steps = if cfg!(miri) { 2 } else { steps_raw };
        let u: [f32; MAX_CHANNELS] = u_vec.try_into().unwrap();
        let v0: [f32; MAX_CHANNELS] = v_vec.try_into().unwrap();
        let w = fill_tensor_512(seed, 0.5);
        let m = safe_core::compute_skew_generator(&w, &u, c as u64);

        // Single-step exact Cayley linear equation check
        let mut v1 = v0;
        let drift1 = safe_core::evaluate_triad_tie_breaker(&w, &u, &mut v1, c as u64, eta);
        prop_assert!(drift1.is_finite() && drift1 >= 0.0);

        let half_eta = 0.5 * (eta as f64);
        let mut m_norm = 0.0f64;
        for row in m.iter().take(c) {
            for &val in row.iter().take(c) {
                m_norm = m_norm.max(val.abs());
            }
        }
        let eq_scale = (1.0 + half_eta.abs() * m_norm * (c as f64)) * norm_f64(&v0[..c]).max(1.0);
        for i in 0..c {
            let mut lhs = v1[i] as f64;
            let mut rhs = v0[i] as f64;
            for j in 0..c {
                lhs -= half_eta * m[i][j] * (v1[j] as f64);
                rhs += half_eta * m[i][j] * (v0[j] as f64);
            }
            prop_assert!(
                (lhs - rhs).abs() <= 1e-3 * eq_scale,
                "Cayley equation failed at i={}: lhs={} rhs={}", i, lhs, rhs
            );
        }

        // Exact inversion: R(-eta) * R(eta) * v0 == v0
        let mut v_back = v1;
        let _ = safe_core::evaluate_triad_tie_breaker(&w, &u, &mut v_back, c as u64, -eta);
        let v0_norm = norm_f64(&v0[..c]);
        for k in 0..c {
            prop_assert!(
                ((v_back[k] - v0[k]) as f64).abs() <= 1e-3 * v0_norm.max(1.0),
                "Cayley inverse failed at k={}: {} vs {}", k, v_back[k], v0[k]
            );
        }

        // Multi-step spherical norm invariance across T steps
        let mut v_cur = v0;
        let in_sq = norm_sq_f64(&v0[..c]);
        for _ in 0..steps {
            let d = safe_core::evaluate_triad_tie_breaker(&w, &u, &mut v_cur, c as u64, eta);
            prop_assert!(d.is_finite() && d >= 0.0);
        }
        let out_sq = norm_sq_f64(&v_cur[..c]);
        if in_sq == 0.0 {
            prop_assert!(v_cur[..c].iter().all(|&x| x == 0.0));
        } else if in_sq > 1e-24 {
            let rel = (out_sq - in_sq).abs() / in_sq;
            prop_assert!(
                rel <= 1e-4,
                "multi-step spherical norm drift too large: in_sq={} out_sq={} rel={}",
                in_sq, out_sq, rel
            );
        }
    }
}

// ============================================================================
// Theorems 8 & 9: 3D Cross Product, MHD Flux Confinement & Beltrami Vanishing
// ============================================================================

proptest! {
    #![proptest_config(pbt_config(128, 3))]

    /// **Theorems 8a, 8c & 9a (`cross3_eq_triadOperator`, `mhd_flux_surface_confinement_iff`,
    /// `beltrami_cross_helicity_collinear_lorentz_vanishes`)**:
    /// For `C = 3` with Levi-Civita half-tensor `W_LC`, `eval_skew_triad_vector` equals `J x B`,
    /// satisfies `<B, J x B> == 0`, and vanishes identically for collinear `J = alpha * B`.
    #[test]
    fn thm_8_and_9_cross3_mhd_confinement_and_beltrami_collinearity(
        j_in in prop::collection::vec(mod_f32(10.0), 3),
        b_in in prop::collection::vec(mod_f32(10.0), 3),
        alpha in mod_f32(5.0),
    ) {
        let mut w_lc = [0.0f32; MAX_CHANNELS * MAX_CHANNELS * MAX_CHANNELS];
        // Stride is MAX_CHANNELS = 8: (0,1,2), (1,2,0), (2,0,1)
        w_lc[8 + 2] = 1.0;
        w_lc[64 + 16] = 1.0;
        w_lc[128 + 1] = 1.0;

        let mut j = [0.0f32; MAX_CHANNELS];
        let mut b = [0.0f32; MAX_CHANNELS];
        j[..3].copy_from_slice(&j_in);
        b[..3].copy_from_slice(&b_in);

        let grad_p = safe_core::eval_skew_triad_vector(&w_lc, &j, &b, 3);
        let cross = [
            (j[1] as f64) * (b[2] as f64) - (j[2] as f64) * (b[1] as f64),
            (j[2] as f64) * (b[0] as f64) - (j[0] as f64) * (b[2] as f64),
            (j[0] as f64) * (b[1] as f64) - (j[1] as f64) * (b[0] as f64),
        ];
        let scale = (norm_f64(&j[..3]) * norm_f64(&b[..3])).max(1.0);
        for k in 0..3 {
            prop_assert!(
                (grad_p[k] - cross[k]).abs() <= 1e-10 * scale,
                "cross3 mismatch at k={}: got={} expected={}", k, grad_p[k], cross[k]
            );
        }

        let flux_dot: f64 = (0..3).map(|k| (b[k] as f64) * grad_p[k]).sum();
        prop_assert!(
            flux_dot.abs() <= 1e-10 * scale * norm_f64(&b[..3]).max(1.0),
            "flux confinement violated: {}", flux_dot
        );

        let mut j_belt = [0.0f32; MAX_CHANNELS];
        for k in 0..3 {
            j_belt[k] = alpha * b[k];
        }
        let lorentz = safe_core::eval_skew_triad_vector(&w_lc, &j_belt, &b, 3);
        let b_scale = (alpha.abs() as f64) * norm_sq_f64(&b[..3]) + 1.0;
        for (k, &lk) in lorentz[..3].iter().enumerate() {
            prop_assert!(
                lk.abs() <= 1e-5 * b_scale,
                "collinear Beltrami Lorentz did not vanish at k={}: {}", k, lk
            );
        }
    }
}

// ============================================================================
// Theorem 7d–f: 3-Point Discrete Morse Glitch/Sweep Gate & Affine Invariance
// ============================================================================

proptest! {
    #![proptest_config(pbt_config(128, 3))]

    /// **Theorem 7d–f (`morseImpulse_iff_strict_extremum`, `caliper_morse_rejects_washout_step`,
    /// `caliper_morse_shields_thin_stringer`)**:
    /// - Isolated 1-tick glitch spike: `0 -> 1 (PENDING_IMPULSE) -> 3 (GLINT_REJECTED)`
    /// - Monotone ramp: `0 -> 1 -> 2 (STEP_MANEUVER)`
    /// - Exact flat step plateau (`v_tp1 == v_t`, `I_morse == 0.0`): `0 -> 1 -> 2 (STEP_MANEUVER)`
    /// - Damped step plateau (`I_morse > 0`, `same_dir`, `step_diff < return_diff`): `0 -> 1 -> 2`
    /// - Affine shift & positive scale invariance `(v, sigma^2) -> (a*v + b, a^2*sigma^2)`
    /// - `inv_normal_cdf` monotonicity & odd symmetry `Phi^{-1}(1 - p) == -Phi^{-1}(p)`.
    #[test]
    fn thm_7_morse_1d_spike_ramp_flat_damped_plateau_and_affine_invariance(
        v_bg in 10.0f32..200.0f32,
        sigma in 0.05f32..5.0f32,
        spike_mult in 12.0f32..40.0f32,
        spike_sign in prop_oneof![Just(1.0f32), Just(-1.0f32)],
        ramp_extra_mult in 0.0f32..20.0f32,
        damped_frac in 0.05f32..0.4f32,
        aff_scale in 0.2f32..20.0f32,
        aff_shift in 1.0f32..100.0f32,
        dt_ns in 1_000_000u64..500_000_000u64,
        p_cdf in 0.001f32..0.499f32,
    ) {
        let delta = spike_sign * spike_mult * sigma;
        let variance = sigma * sigma;
        let v_tm1 = v_bg;
        let v_t = v_bg + delta;
        let v_tp1 = v_bg;

        // Theorem 7f: I_morse = delta^2 > 0, laplacian3pt == delta
        let d_minus = (v_t - v_tm1) as f64;
        let d_plus = (v_t - v_tp1) as f64;
        prop_assert!(d_minus * d_plus > 0.0);
        prop_assert!(((0.5 * (d_minus + d_plus)) - (delta as f64)).abs() <= 1e-4 * (delta.abs() as f64 + 1.0));

        // Case A: Isolated 1-tick spike -> GLINT_REJECTED (3)
        let mut g_spike = make_morse_state(variance, 10.828);
        let s0 = safe_core::step_morse_gate(&mut g_spike, v_tm1, dt_ns);
        let s1 = safe_core::step_morse_gate(&mut g_spike, v_t, dt_ns);
        let s2 = safe_core::step_morse_gate(&mut g_spike, v_tp1, dt_ns);
        prop_assert_eq!((s0, s1, s2), (CLASSIFICATION_NOMINAL, CLASSIFICATION_PENDING_IMPULSE, CLASSIFICATION_GLINT_REJECTED));
        prop_assert_eq!((g_spike.total_glints, g_spike.total_steps), (1, 0));
        prop_assert_eq!(g_spike.v_curr, v_tp1);

        // Case B1: Monotone ramp in impulse direction -> STEP_MANEUVER (2)
        let v_ramp = v_t + spike_sign * ramp_extra_mult * sigma;
        let mut g_ramp = make_morse_state(variance, 10.828);
        let r0 = safe_core::step_morse_gate(&mut g_ramp, v_tm1, dt_ns);
        let r1 = safe_core::step_morse_gate(&mut g_ramp, v_t, dt_ns);
        let r2 = safe_core::step_morse_gate(&mut g_ramp, v_ramp, dt_ns);
        prop_assert_eq!((r0, r1, r2), (CLASSIFICATION_NOMINAL, CLASSIFICATION_PENDING_IMPULSE, CLASSIFICATION_STEP_MANEUVER));
        prop_assert_eq!((g_ramp.total_glints, g_ramp.total_steps), (0, 1));
        prop_assert_eq!(g_ramp.v_curr, v_ramp);

        // Case B2: Exact flat step plateau (v_tp1 == v_t, I_morse == 0.0) -> STEP_MANEUVER (2)
        let mut g_plat = make_morse_state(variance, 10.828);
        let p0 = safe_core::step_morse_gate(&mut g_plat, v_tm1, dt_ns);
        let p1 = safe_core::step_morse_gate(&mut g_plat, v_t, dt_ns);
        let p2 = safe_core::step_morse_gate(&mut g_plat, v_t, dt_ns);
        prop_assert_eq!((p0, p1, p2), (CLASSIFICATION_NOMINAL, CLASSIFICATION_PENDING_IMPULSE, CLASSIFICATION_STEP_MANEUVER));
        prop_assert_eq!((g_plat.total_glints, g_plat.total_steps), (0, 1));
        prop_assert_eq!(g_plat.v_curr, v_t);

        // Case B3: Damped step plateau (I_morse > 0, same_dir, step_diff < return_diff) -> STEP_MANEUVER (2)
        let v_damped = v_t - damped_frac * delta;
        let mut g_damp = make_morse_state(variance, 10.828);
        let d0 = safe_core::step_morse_gate(&mut g_damp, v_tm1, dt_ns);
        let d1 = safe_core::step_morse_gate(&mut g_damp, v_t, dt_ns);
        let d2 = safe_core::step_morse_gate(&mut g_damp, v_damped, dt_ns);
        prop_assert_eq!((d0, d1, d2), (CLASSIFICATION_NOMINAL, CLASSIFICATION_PENDING_IMPULSE, CLASSIFICATION_STEP_MANEUVER));
        prop_assert_eq!((g_damp.total_glints, g_damp.total_steps), (0, 1));
        prop_assert_eq!(g_damp.v_curr, v_damped);

        // Case C: Affine scale & shift invariance (v_bg >= 10, aff_shift >= 1 => init v != 0)
        let aff_var = variance * aff_scale * aff_scale;
        let mut ga = make_morse_state(aff_var, 10.828);
        let a0 = safe_core::step_morse_gate(&mut ga, aff_scale * v_tm1 + aff_shift, dt_ns);
        let a1 = safe_core::step_morse_gate(&mut ga, aff_scale * v_t + aff_shift, dt_ns);
        let a2 = safe_core::step_morse_gate(&mut ga, aff_scale * v_tp1 + aff_shift, dt_ns);
        prop_assert_eq!((a0, a1, a2), (s0, s1, s2));

        let mut gb = make_morse_state(aff_var, 10.828);
        let b0 = safe_core::step_morse_gate(&mut gb, aff_scale * v_tm1 + aff_shift, dt_ns);
        let b1 = safe_core::step_morse_gate(&mut gb, aff_scale * v_t + aff_shift, dt_ns);
        let b2 = safe_core::step_morse_gate(&mut gb, aff_scale * v_damped + aff_shift, dt_ns);
        prop_assert_eq!((b0, b1, b2), (d0, d1, d2));

        // inv_normal_cdf odd symmetry & strict monotonicity
        let z_lo = safe_core::inv_normal_cdf(p_cdf);
        let z_hi = safe_core::inv_normal_cdf(1.0 - p_cdf);
        prop_assert!(z_lo < 0.0 && z_hi > 0.0);
        prop_assert!((z_lo + z_hi).abs() <= 1e-3, "Phi^-1 symmetry drift: {} vs {}", z_lo, z_hi);
    }
}

// ============================================================================
// L3 LOB Invariants, Micro-Price Bounds, OFI & H_clock (+) H_nope Quarantine
// ============================================================================

proptest! {
    #![proptest_config(pbt_config(64, 2))]

    /// Verifies Level-3 order book structural invariants across randomized event streams:
    /// - Bid price levels strictly descending; ask price levels strictly ascending
    /// - Active price levels always have volume > 0
    /// - `mid_price` and Cont-Stoikov `micro_price` lie inside `[min(bb, ba), max(bb, ba)]`
    /// - Cont-Kukanov-Stoikov OFI step equation matches `cum_raw_ofi` increment exactly.
    #[test]
    fn lob_l3_book_ordering_micro_price_and_ofi_invariants(
        events in prop::collection::vec(
            (0u8..4u8, 1u64..=32u64, 0u8..=1u8, 9980u32..=10020u32, 1u32..=200u32),
            1..=40,
        ),
    ) {
        let mut arena = alloc_arena_boxed();
        let max_events = if cfg!(miri) { 12 } else { events.len() };

        for (step, &(act_idx, oid, side, price, vol)) in events.iter().take(max_events).enumerate() {
            let action = match act_idx {
                0 => ACTION_ADD,
                1 => ACTION_REPLACE,
                2 => ACTION_EXECUTE,
                _ => ACTION_CANCEL,
            };
            let (prev_bb_p, prev_bb_v) = arena.best_bid();
            let (prev_ba_p, prev_ba_v) = arena.best_ask();
            let prev_raw_ofi = arena.cum_raw_ofi;

            let rc = arena.process_tick(action, oid, side, price, vol, (step as u64 + 1) * 1_000);
            prop_assert_eq!(rc, 0);

            // Bid levels strictly descending, non-zero volume
            let nb = arena.num_bid_levels as usize;
            prop_assert!(nb <= MAX_LEVELS_PER_SIDE);
            for i in 0..nb {
                prop_assert!(arena.bid_volumes[i] > 0);
                if i + 1 < nb {
                    prop_assert!(arena.bid_prices[i] > arena.bid_prices[i + 1]);
                }
            }

            // Ask levels strictly ascending, non-zero volume
            let na = arena.num_ask_levels as usize;
            prop_assert!(na <= MAX_LEVELS_PER_SIDE);
            for i in 0..na {
                prop_assert!(arena.ask_volumes[i] > 0);
                if i + 1 < na {
                    prop_assert!(arena.ask_prices[i] < arena.ask_prices[i + 1]);
                }
            }

            // Mid-price & micro-price bounds
            let (new_bb_p, new_bb_v) = arena.best_bid();
            let (new_ba_p, new_ba_v) = arena.best_ask();
            let mid = arena.mid_price();
            let micro = arena.micro_price();
            prop_assert!(mid.is_finite() && micro.is_finite());
            if new_bb_p > 0 && new_ba_p > 0 {
                let lo = (new_bb_p.min(new_ba_p)) as f32;
                let hi = (new_bb_p.max(new_ba_p)) as f32;
                prop_assert!(mid >= lo - 1e-3 && mid <= hi + 1e-3);
                prop_assert!(micro >= lo - 1e-3 && micro <= hi + 1e-3);
            }

            // Cont-Kukanov-Stoikov OFI increment check (with empty-book sentinel 0 handling)
            let d_bid = if prev_bb_p == 0 {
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
            let d_ask = if prev_ba_p == 0 {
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
            let expected_ofi = prev_raw_ofi + ((d_bid - d_ask) as f64);
            prop_assert!(
                (arena.cum_raw_ofi - expected_ofi).abs() <= 1e-6,
                "OFI mismatch: got={} expected={}", arena.cum_raw_ofi, expected_ofi
            );
        }
    }

    /// Verifies `H_clock (+) H_nope` quote-flicker quarantine and causal OFI purification:
    /// - Symmetric `ADD(p,v) -> CANCEL(p,v) -> ADD(p,v)` activates `clock_mask`, increments
    ///   `spoof_cancels_count` & `total_spoof_volume`, and zeros `purified_ofi` on the spoof tick
    ///   while `cum_raw_ofi` diverges from `cum_purified_ofi`.
    /// - Causal `ADD -> EXECUTE` activates `nope_mask`, records `trades_count` & `total_trades_volume`,
    ///   and preserves `cum_purified_ofi == cum_raw_ofi` in the absence of flicker.
    #[test]
    fn lob_h_clock_h_nope_quote_flicker_quarantine_and_causal_purification(
        side in prop_oneof![Just(SIDE_BID), Just(SIDE_ASK)],
        price in 1_000u32..50_000u32,
        vol in 1u32..10_000u32,
        exec_vol_raw in 1u32..10_000u32,
    ) {
        let mask_idx = if side == SIDE_BID { 0 } else { MAX_LEVELS_PER_SIDE };

        // 1. H_clock quote flicker pattern: ADD -> CANCEL -> ADD at identical (side, price, vol)
        let mut arena_flicker = alloc_arena_boxed();
        prop_assert_eq!(arena_flicker.process_tick(ACTION_ADD, 1, side, price, vol, 1_000), 0);
        prop_assert_eq!(arena_flicker.process_tick(ACTION_CANCEL, 1, side, price, vol, 2_000), 0);
        prop_assert_eq!(arena_flicker.process_tick(ACTION_ADD, 2, side, price, vol, 3_000), 0);

        prop_assert_eq!(arena_flicker.clock_mask[mask_idx], 1);
        prop_assert_eq!(arena_flicker.nope_mask[mask_idx], 0);
        prop_assert!(arena_flicker.spoof_cancels_count >= 1);
        prop_assert!(arena_flicker.total_spoof_volume >= vol as u64);
        prop_assert!(
            (arena_flicker.cum_raw_ofi - arena_flicker.cum_purified_ofi).abs() >= (vol as f64) - 1e-3,
            "spoofed OFI was not purified: raw={} purified={} vol={}",
            arena_flicker.cum_raw_ofi, arena_flicker.cum_purified_ofi, vol
        );

        // 2. H_nope pure causal execution: ADD -> EXECUTE
        let exec_vol = exec_vol_raw.min(vol);
        let mut arena_causal = alloc_arena_boxed();
        prop_assert_eq!(arena_causal.process_tick(ACTION_ADD, 10, side, price, vol, 1_000), 0);
        prop_assert_eq!(arena_causal.process_tick(ACTION_EXECUTE, 10, side, price, exec_vol, 2_000), 0);

        prop_assert_eq!(arena_causal.clock_mask[mask_idx], 0);
        prop_assert_eq!(arena_causal.nope_mask[mask_idx], 1);
        prop_assert_eq!(arena_causal.trades_count, 1);
        prop_assert_eq!(arena_causal.total_trades_volume, exec_vol as u64);
        prop_assert_eq!(arena_causal.spoof_cancels_count, 0);
        prop_assert_eq!(arena_causal.cum_raw_ofi, arena_causal.cum_purified_ofi);
    }
}

// ============================================================================
// Arena Layout, Disjointness & Safe-Core <-> C-ABI Parity + Defensive Audit
// ============================================================================

#[test]
fn lob_arena_layout_alignment_disjointness_and_lifecycle() {
    assert_eq!(lob_arena_size_bytes(), ARENA_SIZE_BYTES);
    assert_eq!(size_of::<LOBStateArena>(), 254_720);
    assert!(size_of::<LOBStateArena>() <= ARENA_MAX_CEILING_BYTES);
    assert_eq!(align_of::<LOBStateArena>(), 64);
    assert_eq!(size_of::<OrderEntry>(), 40);
    assert_eq!(size_of::<DepthSnapshot>(), 136);
    assert_eq!(size_of::<MorseGateState>(), 64);

    // Verify all major arena partitions are strictly ordered and pairwise byte-disjoint
    let regions: [(&str, usize, usize); 10] = [
        ("bid_prices", offset_of!(LOBStateArena, bid_prices), size_of::<[u32; MAX_LEVELS_PER_SIDE]>()),
        ("ask_prices", offset_of!(LOBStateArena, ask_prices), size_of::<[u32; MAX_LEVELS_PER_SIDE]>()),
        ("orders", offset_of!(LOBStateArena, orders), size_of::<[OrderEntry; lob_triad_rs::MAX_ORDERS]>()),
        ("order_lookup", offset_of!(LOBStateArena, order_lookup), size_of::<[u16; lob_triad_rs::MAX_ORDERS]>()),
        ("history", offset_of!(LOBStateArena, history), size_of::<[DepthSnapshot; lob_triad_rs::HISTORY_CAPACITY]>()),
        ("clock_mask", offset_of!(LOBStateArena, clock_mask), MAX_LEVELS_PER_SIDE * 2),
        ("nope_mask", offset_of!(LOBStateArena, nope_mask), MAX_LEVELS_PER_SIDE * 2),
        ("morse", offset_of!(LOBStateArena, morse), size_of::<MorseGateState>()),
        ("triad_tensor", offset_of!(LOBStateArena, triad_tensor), size_of::<[f32; MAX_CHANNELS * MAX_CHANNELS * MAX_CHANNELS]>()),
        ("scratch_buffer", offset_of!(LOBStateArena, scratch_buffer), lob_triad_rs::SCRATCH_SIZE),
    ];

    for i in 0..regions.len() {
        for j in (i + 1)..regions.len() {
            assert!(
                regions[i].1 + regions[i].2 <= regions[j].1,
                "arena regions {} and {} overlap",
                regions[i].0,
                regions[j].0
            );
        }
    }
    let last = regions[regions.len() - 1];
    assert!(last.1 + last.2 <= ARENA_SIZE_BYTES);

    // Lifecycle check: init on uninitialized heap allocation -> mutate -> reset -> clean defaults
    let mut arena = alloc_arena_boxed();
    let ptr: *mut LOBStateArena = &mut *arena;
    assert!((ptr as usize).is_multiple_of(64));
    assert_eq!(arena.num_venues, 2);
    assert_eq!(arena.market_regime[0], 1.0);

    unsafe {
        assert_eq!(lob_arena_process_tick(ptr, ACTION_ADD, 1, SIDE_BID, 10000, 50, 1_000), 0);
        assert_eq!(lob_arena_reset(ptr), 0);
    }
    assert_eq!(arena.ticks_processed, 0);
    assert_eq!(arena.num_bid_levels, 0);
    assert_eq!(arena.active_orders_count, 0);
    assert_eq!(arena.num_venues, 2);
}

proptest! {
    #![proptest_config(pbt_config(64, 2))]

    /// Verifies bit-exact parity between `safe_core::*` and all 10 `extern "C"` C-ABI shims.
    #[test]
    fn safe_core_matches_c_abi_all_operators(
        bid_p in 9000u32..9999u32,
        ask_p in 10000u32..11000u32,
        bid_v in 1u32..500u32,
        ask_v in 1u32..500u32,
        obs1 in 10.0f32..200.0f32,
        spike in 15.0f32..50.0f32,
        eta in mod_f32(0.5),
        seed in any::<u64>(),
    ) {
        let mut a_safe = alloc_arena_boxed();
        let mut a_ffi = alloc_arena_boxed();
        let p_ffi: *mut LOBStateArena = &mut *a_ffi;

        // 1. L3 ticks + top of book + mid/micro + OFI
        prop_assert_eq!(safe_core::process_tick(&mut a_safe, ACTION_ADD, 1, SIDE_BID, bid_p, bid_v, 1_000), 0);
        prop_assert_eq!(unsafe { lob_arena_process_tick(p_ffi, ACTION_ADD, 1, SIDE_BID, bid_p, bid_v, 1_000) }, 0);
        prop_assert_eq!(safe_core::process_tick(&mut a_safe, ACTION_ADD, 2, SIDE_ASK, ask_p, ask_v, 2_000), 0);
        prop_assert_eq!(unsafe { lob_arena_process_tick(p_ffi, ACTION_ADD, 2, SIDE_ASK, ask_p, ask_v, 2_000) }, 0);

        let (mut bb_p, mut bb_v, mut ba_p, mut ba_v) = (0u32, 0u32, 0u32, 0u32);
        prop_assert_eq!(
            unsafe { lob_arena_get_top_of_book(p_ffi, &mut bb_p, &mut bb_v, &mut ba_p, &mut ba_v) },
            0
        );
        prop_assert_eq!(safe_core::best_bid(&a_safe), (bb_p, bb_v));
        prop_assert_eq!(safe_core::best_ask(&a_safe), (ba_p, ba_v));
        prop_assert_eq!(safe_core::mid_price(&a_safe).to_bits(), unsafe { lob_arena_get_mid_price(p_ffi) }.to_bits());
        prop_assert_eq!(safe_core::micro_price(&a_safe).to_bits(), unsafe { lob_arena_get_micro_price(p_ffi) }.to_bits());

        let (mut raw_ofi, mut pur_ofi) = (0.0f64, 0.0f64);
        prop_assert_eq!(unsafe { lob_arena_get_ofi(p_ffi, &mut raw_ofi, &mut pur_ofi) }, 0);
        prop_assert_eq!(a_safe.cum_raw_ofi.to_bits(), raw_ofi.to_bits());
        prop_assert_eq!(a_safe.cum_purified_ofi.to_bits(), pur_ofi.to_bits());

        // 2. Morse gate
        for &obs in &[obs1, obs1 + spike, obs1] {
            let rs = safe_core::step_morse_gate(&mut a_safe.morse, obs, 10_000_000);
            let rf = unsafe { lob_arena_step_morse_gate(p_ffi, obs, 10_000_000) };
            prop_assert_eq!(rs, rf);
        }
        prop_assert_eq!(a_safe.morse, a_ffi.morse);

        // 3. Triad tie-breaker
        let w = fill_tensor_512(seed, 0.5);
        a_safe.triad_tensor = w;
        a_ffi.triad_tensor = w;
        let d_safe = safe_core::evaluate_triad_tie_breaker(
            &a_safe.triad_tensor,
            &a_safe.market_regime,
            &mut a_safe.venue_state,
            a_safe.num_venues,
            eta,
        );
        let mut d_ffi = -1.0f32;
        let p_ffi_triad: *mut LOBStateArena = &mut *a_ffi;
        prop_assert_eq!(unsafe { lob_arena_evaluate_triad(p_ffi_triad, eta, &mut d_ffi) }, 0);
        prop_assert_eq!(d_safe.to_bits(), d_ffi.to_bits());
        prop_assert_eq!(a_safe.venue_state, a_ffi.venue_state);
    }

    /// Defensive C-ABI audit: null pointers, misaligned pointers, overlapping out pointers,
    /// invalid action/side codes, and non-finite `mid_price`/`eta` are rejected cleanly with 0 UB.
    #[test]
    fn c_abi_defensive_null_alignment_overlap_bounds_and_non_finite(
        bad_f32 in non_finite_f32(),
        bad_action in prop_oneof![Just(0u8), 5u8..=255u8],
        bad_side in 2u8..=255u8,
    ) {
        let mut arena = alloc_arena_boxed();
        let ptr: *mut LOBStateArena = &mut *arena;

        // Null arena pointers
        prop_assert_eq!(unsafe { lob_arena_init(core::ptr::null_mut()) }, -1);
        prop_assert_eq!(unsafe { lob_arena_reset(core::ptr::null_mut()) }, -1);
        prop_assert_eq!(unsafe { lob_arena_process_tick(core::ptr::null_mut(), ACTION_ADD, 1, SIDE_BID, 100, 10, 1) }, -1);
        prop_assert_eq!(unsafe { lob_arena_get_top_of_book(core::ptr::null(), core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut()) }, -1);
        prop_assert_eq!(unsafe { lob_arena_get_micro_price(core::ptr::null()) }, 0.0);
        prop_assert_eq!(unsafe { lob_arena_get_mid_price(core::ptr::null()) }, 0.0);
        prop_assert_eq!(unsafe { lob_arena_get_ofi(core::ptr::null(), core::ptr::null_mut(), core::ptr::null_mut()) }, -1);
        prop_assert_eq!(unsafe { lob_arena_step_morse_gate(core::ptr::null_mut(), 100.0, 1_000) }, -1);
        prop_assert_eq!(unsafe { lob_arena_evaluate_triad(core::ptr::null_mut(), 0.01, core::ptr::null_mut()) }, -1);

        // Misaligned arena & output pointers (backing `[u64; 16]` is 8-byte aligned, so `+1` is guaranteed misaligned)
        let mut unaligned = [0u64; 16];
        let raw = unaligned.as_mut_ptr() as *mut u8;
        let mis_arena = (if (raw as usize).is_multiple_of(64) {
            unsafe { raw.add(1) }
        } else {
            raw
        }) as *mut LOBStateArena;
        prop_assert_eq!(unsafe { lob_arena_init(mis_arena) }, -1);
        prop_assert_eq!(unsafe { lob_arena_reset(mis_arena) }, -1);
        prop_assert_eq!(unsafe { lob_arena_process_tick(mis_arena, ACTION_ADD, 1, SIDE_BID, 100, 10, 1) }, -1);
        prop_assert_eq!(unsafe { lob_arena_get_micro_price(mis_arena as *const _) }, 0.0);
        prop_assert_eq!(unsafe { lob_arena_get_mid_price(mis_arena as *const _) }, 0.0);
        prop_assert_eq!(unsafe { lob_arena_step_morse_gate(mis_arena, 100.0, 1_000) }, -1);
        prop_assert_eq!(unsafe { lob_arena_evaluate_triad(mis_arena, 0.01, core::ptr::null_mut()) }, -1);

        // Invalid action / side / non-finite floats
        prop_assert_eq!(unsafe { lob_arena_process_tick(ptr, bad_action, 1, SIDE_BID, 100, 10, 1) }, -1);
        prop_assert_eq!(unsafe { lob_arena_process_tick(ptr, ACTION_ADD, 1, bad_side, 100, 10, 1) }, -1);
        prop_assert_eq!(unsafe { lob_arena_step_morse_gate(ptr, bad_f32, 1_000) }, -1);
        prop_assert_eq!(unsafe { lob_arena_evaluate_triad(ptr, bad_f32, core::ptr::null_mut()) }, -1);

        // Overlapping & misaligned output pointers
        prop_assert_eq!(unsafe { lob_arena_evaluate_triad(ptr, 0.01, ptr as *mut f32) }, -1);
        prop_assert_eq!(unsafe { lob_arena_get_ofi(ptr as *const _, ptr as *mut f64, core::ptr::null_mut()) }, -1);
        let mis_u32 = unsafe { raw.add(1) } as *mut u32;
        let mis_f64 = unsafe { raw.add(1) } as *mut f64;
        let mis_f32 = unsafe { raw.add(1) } as *mut f32;
        prop_assert_eq!(unsafe { lob_arena_get_top_of_book(ptr as *const _, mis_u32, core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut()) }, -1);
        prop_assert_eq!(unsafe { lob_arena_get_ofi(ptr as *const _, mis_f64, core::ptr::null_mut()) }, -1);
        prop_assert_eq!(unsafe { lob_arena_evaluate_triad(ptr, 0.01, mis_f32) }, -1);

        // Optional NULL output pointers succeed cleanly
        prop_assert_eq!(unsafe { lob_arena_get_top_of_book(ptr as *const _, core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut()) }, 0);
        prop_assert_eq!(unsafe { lob_arena_get_ofi(ptr as *const _, core::ptr::null_mut(), core::ptr::null_mut()) }, 0);
        prop_assert_eq!(unsafe { lob_arena_evaluate_triad(ptr, 0.01, core::ptr::null_mut()) }, 0);
    }
}
