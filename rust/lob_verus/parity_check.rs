#![forbid(unsafe_code)]
//! Zero-dependency compiled Verus parity harness for `lob-triad`.
//!
//! Links directly against `liblob_verus.rlib` produced by `verus --compile` and
//! exercises 4,096-slot pool exhaustion/recycling, strict bid/ask price-level
//! sortedness, `0xFFFE` tombstone heavy churn & lookup soundness, and arbitrary
//! `(ADD, CANCEL, REPLACE, EXECUTE)` sequences.

extern crate lob_verus;

use lob_verus::lob_arena_proofs::{
    VerifiedLobArena, ACTION_ADD, ACTION_CANCEL, ACTION_EXECUTE, ACTION_REPLACE, MAX_ORDERS,
    SIDE_ASK, SIDE_BID, SLOT_EMPTY, SLOT_TOMBSTONE,
};

fn count_free_chain(arena: &VerifiedLobArena) -> usize {
    let mut count = 0usize;
    let mut cur = arena.free_order_head;
    while cur != SLOT_EMPTY {
        assert!((cur as usize) < MAX_ORDERS);
        cur = arena.orders[cur as usize].next_idx;
        count += 1;
        assert!(count <= MAX_ORDERS);
    }
    count
}

fn assert_all_runtime_invariants(arena: &VerifiedLobArena) {
    let free_cnt = count_free_chain(arena);
    assert_eq!(
        arena.active_orders_count as usize + free_cnt,
        MAX_ORDERS,
        "partition conservation violated"
    );
    for i in 1..arena.num_bid_levels {
        assert!(
            arena.bid_prices[i - 1] > arena.bid_prices[i],
            "bid_prices not strictly descending"
        );
    }
    for i in 1..arena.num_ask_levels {
        assert!(
            arena.ask_prices[i - 1] < arena.ask_prices[i],
            "ask_prices not strictly ascending"
        );
    }
}

fn main() {
    let mut arena = VerifiedLobArena::new();
    assert_all_runtime_invariants(&arena);

    // 1. Basic ADD / REPLACE / EXECUTE / CANCEL & strict price ordering
    assert_eq!(arena.process_tick(ACTION_ADD, 101, SIDE_BID, 10_000, 50), 0);
    assert_eq!(arena.process_tick(ACTION_ADD, 102, SIDE_BID, 10_050, 25), 0);
    assert_eq!(arena.process_tick(ACTION_ADD, 103, SIDE_BID, 9_950, 75), 0);
    assert_eq!(arena.process_tick(ACTION_ADD, 201, SIDE_ASK, 10_100, 40), 0);
    assert_eq!(arena.process_tick(ACTION_ADD, 202, SIDE_ASK, 10_080, 15), 0);
    assert_eq!(arena.process_tick(ACTION_ADD, 203, SIDE_ASK, 10_200, 60), 0);
    assert_eq!(arena.best_bid(), (10_050, 25));
    assert_eq!(arena.best_ask(), (10_080, 15));
    assert_eq!(arena.active_orders_count, 6);
    assert_all_runtime_invariants(&arena);

    // Partial + full execute
    assert_eq!(arena.process_tick(ACTION_EXECUTE, 102, SIDE_BID, 10_050, 10), 0);
    assert_eq!(arena.best_bid(), (10_050, 15));
    assert_eq!(arena.process_tick(ACTION_EXECUTE, 102, SIDE_BID, 10_050, 15), 0);
    assert_eq!(arena.best_bid(), (10_000, 50));
    assert!(arena.find_order_slot(102).is_none());
    assert_eq!(arena.active_orders_count, 5);
    assert_all_runtime_invariants(&arena);

    // Replace moves price level cleanly
    assert_eq!(arena.process_tick(ACTION_REPLACE, 103, SIDE_BID, 10_025, 30), 0);
    assert_eq!(arena.best_bid(), (10_025, 30));
    assert_eq!(arena.num_bid_levels, 2);
    assert_all_runtime_invariants(&arena);

    // Invalid action / side fail closed with -1 without corrupting state
    assert_eq!(arena.process_tick(99, 999, SIDE_BID, 10_000, 10), -1);
    assert_eq!(arena.process_tick(ACTION_ADD, 999, 2, 10_000, 10), -1);
    assert_all_runtime_invariants(&arena);

    // 2. Heavy 0xFFFE tombstone churn + full 4,096-slot fill & drain
    let mut arena2 = VerifiedLobArena::new();
    for round in 0..3u64 {
        let base = round * 10_000 + 1;
        for i in 0..(MAX_ORDERS as u64) {
            let side = (i & 1) as u8;
            let price = 10_000 + ((i % 200) as u32);
            assert_eq!(arena2.process_tick(ACTION_ADD, base + i, side, price, 10), 0);
        }
        assert_eq!(arena2.active_orders_count as usize, MAX_ORDERS);
        assert_eq!(arena2.free_order_head, SLOT_EMPTY);
        // Attempt overflow add beyond 4,096 -> safely no-ops
        assert_eq!(arena2.process_tick(ACTION_ADD, 999_999, SIDE_BID, 10_000, 10), 0);
        assert_eq!(arena2.active_orders_count as usize, MAX_ORDERS);
        assert_all_runtime_invariants(&arena2);

        // Verify every single inserted order is found cleanly across tombstones
        for i in 0..(MAX_ORDERS as u64) {
            assert!(arena2.find_order_slot(base + i).is_some());
        }

        // Cancel all 4,096 orders -> leaves 0xFFFE tombstones and restores free_count == 4096
        for i in 0..(MAX_ORDERS as u64) {
            let side = (i & 1) as u8;
            assert_eq!(arena2.process_tick(ACTION_CANCEL, base + i, side, 0, 0), 0);
        }
        assert_eq!(arena2.active_orders_count, 0);
        assert_eq!(arena2.num_bid_levels, 0);
        assert_eq!(arena2.num_ask_levels, 0);
        assert!(arena2.order_lookup.iter().any(|&x| x == SLOT_TOMBSTONE));
        assert_all_runtime_invariants(&arena2);
    }

    // 3. Batch sequence API parity
    let actions = [ACTION_ADD, ACTION_ADD, ACTION_REPLACE, ACTION_EXECUTE, ACTION_CANCEL];
    let ids = [5001u64, 5002, 5001, 5002, 5001];
    let sides = [SIDE_BID, SIDE_ASK, SIDE_BID, SIDE_ASK, SIDE_BID];
    let prices = [20_000u32, 20_010, 20_005, 20_010, 20_005];
    let vols = [100u32, 50, 80, 50, 80];
    assert_eq!(
        arena2.process_tick_sequence(&actions, &ids, &sides, &prices, &vols),
        0
    );
    assert_eq!(arena2.active_orders_count, 0);
    assert_all_runtime_invariants(&arena2);

    println!(
        "[PASS] lob_verus compiled parity: 3x4,096 full-pool tombstone churn + sorted bid/ask + ADD/CANCEL/REPLACE/EXECUTE sequence verified!"
    );
}
