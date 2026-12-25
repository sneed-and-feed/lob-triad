#![forbid(unsafe_code)]
//! Standalone Verus (`0.2026.12.20`) unbounded refinement verification crate
//! for `lob-triad` (Blueprint 4B).
//!
//! Proves directly on executable Rust mirroring `lob_triad_rs::safe_core::LOBStateArena`:
//! 1. 4,096-slot intrusive order-pool partition conservation (`active_count + free_count == 4096`)
//!    and acyclic disjoint free-list well-formedness.
//! 2. Price-level sortedness (`bid_prices[0..num_bid_levels]` strictly descending,
//!    `ask_prices[0..num_ask_levels]` strictly ascending, `<= 256` levels per side).
//! 3. `0xFFFE` tombstone open-addressing lookup soundness (`find_order_slot(id) == Some(s)`
//!    if and only if slot `s` is active with `orders[s].order_id == id`).
//! 4. Panic-freedom and invariant preservation across arbitrary unbounded
//!    `(ADD, CANCEL, REPLACE, EXECUTE)` tick sequences.

pub mod lob_arena_proofs;
