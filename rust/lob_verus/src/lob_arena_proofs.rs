#![forbid(unsafe_code)]
//! Unbounded Verus proofs for `LOBStateArena` (`lob_triad_rs/src/safe_core.rs`):
//! - 4,096-slot intrusive order-pool partition conservation (`active_count + free_count == 4096`)
//! - Strict price-level sortedness (`bid_prices` strictly descending, `ask_prices` strictly ascending)
//! - `0xFFFE` tombstone open-addressing lookup soundness & completeness
//! - Panic-freedom across arbitrary `(ADD, CANCEL, REPLACE, EXECUTE)` event sequences

use vstd::prelude::*;

verus! {

pub const MAX_LEVELS_PER_SIDE: usize = 256;
pub const MAX_ORDERS: usize = 4096;
pub const ORDER_MASK: usize = 4095;

pub const SLOT_EMPTY: u16 = 0xFFFF;
pub const SLOT_TOMBSTONE: u16 = 0xFFFE;

pub const SIDE_BID: u8 = 0;
pub const SIDE_ASK: u8 = 1;

pub const ACTION_ADD: u8 = 1;
pub const ACTION_CANCEL: u8 = 2;
pub const ACTION_REPLACE: u8 = 3;
pub const ACTION_EXECUTE: u8 = 4;

pub const FLAG_ACTIVE: u8 = 0x01;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrderSlot {
    pub order_id: u64,
    pub price: u32,
    pub volume: u32,
    pub side: u8,
    pub flags: u8,
    pub next_idx: u16,
}

impl OrderSlot {
    #[verifier::opaque]
    pub open spec fn is_active(&self) -> bool {
        (self.flags & FLAG_ACTIVE) != 0
    }
}

proof fn lemma_flags_active_value(slot: OrderSlot)
    ensures
        slot.flags == 0 ==> !slot.is_active(),
        slot.flags == FLAG_ACTIVE ==> slot.is_active(),
        ((slot.flags & FLAG_ACTIVE) != 0) <==> slot.is_active(),
{
    reveal(OrderSlot::is_active);
    assert((0u8 & 1u8) == 0u8 && (1u8 & 1u8) != 0u8) by (bit_vector);
}

/// Verified Level-3 Order Book mirroring `LOBStateArena` intrusive pool, sorted price levels,
/// and `0xFFFE` tombstone open-addressing hash table.
pub struct VerifiedLobArena {
    pub bid_prices: Vec<u32>,
    pub bid_volumes: Vec<u32>,
    pub bid_order_counts: Vec<u16>,
    pub num_bid_levels: usize,

    pub ask_prices: Vec<u32>,
    pub ask_volumes: Vec<u32>,
    pub ask_order_counts: Vec<u16>,
    pub num_ask_levels: usize,

    pub orders: Vec<OrderSlot>,
    pub order_lookup: Vec<u16>,
    pub free_order_head: u16,
    pub active_orders_count: u16,

    /// Ghost sequence of free-list slot indices starting from `free_order_head`.
    pub free_list: Ghost<Seq<usize>>,
    /// Ghost map from each active slot `s` to its table index `t in 0..MAX_ORDERS`
    /// where `order_lookup[t] == s as u16`.
    pub slot_to_table: Ghost<Map<usize, usize>>,
}

/// Pure hash function matching `lob_triad_rs::safe_core::hash_order_id`.
/// Marked opaque so lookup/insert/remove proofs treat it as a pure uninterpreted function
/// without invoking 64-bit bit-vector arithmetic inside quantifiers.
#[verifier::opaque]
pub open spec fn spec_hash_order_id(order_id: u64) -> usize {
    let x1 = order_id ^ (order_id >> 33u64);
    let x2 = x1.wrapping_mul(0xff51_afd7_ed55_8ccd_u64);
    let x3 = x2 ^ (x2 >> 33u64);
    ((x3 as usize) & ORDER_MASK)
}

pub fn hash_order_id(order_id: u64) -> (h: usize)
    ensures
        h == spec_hash_order_id(order_id),
        h < MAX_ORDERS,
{
    let mut x = order_id;
    x = x ^ (x >> 33u64);
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd_u64);
    x = x ^ (x >> 33u64);
    let h = (x as usize) & ORDER_MASK;
    proof {
        reveal(spec_hash_order_id);
        assert(((x as usize) & 4095usize) < 4096usize) by (bit_vector);
    }
    h
}

pub open spec fn probe_idx(hash: usize, probe: nat) -> usize {
    (((hash as nat + probe) % (MAX_ORDERS as nat)) as usize)
}

proof fn lemma_probe_mask_eq(hash: usize, probe: usize)
    requires
        hash < MAX_ORDERS,
        probe < MAX_ORDERS,
    ensures
        (((hash + probe) as usize) & ORDER_MASK) < MAX_ORDERS,
        (((hash + probe) as usize) & ORDER_MASK) == probe_idx(hash, probe as nat),
{
    let s: usize = (hash + probe) as usize;
    assert((s & 4095usize) < 4096usize && (s & 4095usize) == (s % 4096usize)) by (bit_vector)
        requires s < 8192usize;
}

proof fn lemma_probe_bijection(hash: usize, t: usize)
    requires
        hash < MAX_ORDERS,
        t < MAX_ORDERS,
    ensures
        exists|p: nat| p < MAX_ORDERS && probe_idx(hash, p) == t,
{
    let p: nat = if t >= hash {
        (t - hash) as nat
    } else {
        (MAX_ORDERS - hash + t) as nat
    };
    assert(p < MAX_ORDERS);
    assert(probe_idx(hash, p) == t);
}

proof fn lemma_probe_injective(hash: usize, p1: nat, p2: nat)
    requires
        hash < MAX_ORDERS,
        p1 < MAX_ORDERS,
        p2 < MAX_ORDERS,
        probe_idx(hash, p1) == probe_idx(hash, p2),
    ensures
        p1 == p2,
{
}

/// Counts active slots in `orders[0..n]`.
pub open spec fn spec_count_active(orders: Seq<OrderSlot>, n: nat) -> nat
    decreases n,
{
    if n == 0 {
        0
    } else {
        spec_count_active(orders, (n - 1) as nat)
            + (if orders[(n - 1) as int].is_active() { 1nat } else { 0nat })
    }
}

proof fn lemma_count_active_update(orders: Seq<OrderSlot>, idx: int, new_slot: OrderSlot, n: nat)
    requires
        0 <= idx < orders.len(),
        n <= orders.len(),
    ensures
        n <= idx ==> spec_count_active(orders.update(idx, new_slot), n) == spec_count_active(orders, n),
        n > idx ==> spec_count_active(orders.update(idx, new_slot), n)
            + (if orders[idx].is_active() { 1nat } else { 0nat })
            == spec_count_active(orders, n) + (if new_slot.is_active() { 1nat } else { 0nat }),
    decreases n,
{
    if n > 0 {
        lemma_count_active_update(orders, idx, new_slot, (n - 1) as nat);
    }
}

proof fn lemma_count_active_zero_all_inactive(orders: Seq<OrderSlot>, n: nat)
    requires
        n <= orders.len(),
        forall|i: int| 0 <= i < n ==> !orders[i].is_active(),
    ensures
        spec_count_active(orders, n) == 0,
    decreases n,
{
    if n > 0 {
        lemma_count_active_zero_all_inactive(orders, (n - 1) as nat);
    }
}

/// Opaque probe-chain reachability predicate: for table index `t` reached from `h`,
/// every probe slot strictly preceding `t` is non-`SLOT_EMPTY` (occupied or `0xFFFE` tombstone).
#[verifier::opaque]
pub open spec fn spec_probe_chain_ok(lookup: Seq<u16>, h: usize, t: usize) -> bool {
    forall|p: nat| p < MAX_ORDERS ==> (
        (forall|q: nat| q < p ==> probe_idx(h, q) != t)
        && probe_idx(h, p) != t
        ==> #[trigger] lookup[probe_idx(h, p) as int] != SLOT_EMPTY
    )
}

proof fn lemma_probe_chain_non_empty_write(
    lookup: Seq<u16>,
    h: usize,
    t: usize,
    write_idx: usize,
    new_val: u16,
)
    requires
        lookup.len() == MAX_ORDERS,
        write_idx < MAX_ORDERS,
        new_val != SLOT_EMPTY,
        spec_probe_chain_ok(lookup, h, t),
    ensures
        spec_probe_chain_ok(lookup.update(write_idx as int, new_val), h, t),
{
    reveal(spec_probe_chain_ok);
}

impl VerifiedLobArena {
    /// Strict price-level sortedness invariant:
    /// - `bid_prices[0..num_bid_levels]` strictly descending
    /// - `ask_prices[0..num_ask_levels]` strictly ascending
    pub open spec fn levels_inv(&self) -> bool {
        &&& self.bid_prices.len() == MAX_LEVELS_PER_SIDE
        &&& self.bid_volumes.len() == MAX_LEVELS_PER_SIDE
        &&& self.bid_order_counts.len() == MAX_LEVELS_PER_SIDE
        &&& self.num_bid_levels <= MAX_LEVELS_PER_SIDE
        &&& forall|i: int, j: int|
            0 <= i < j && j < self.num_bid_levels ==> self.bid_prices[i] > self.bid_prices[j]
        &&& self.ask_prices.len() == MAX_LEVELS_PER_SIDE
        &&& self.ask_volumes.len() == MAX_LEVELS_PER_SIDE
        &&& self.ask_order_counts.len() == MAX_LEVELS_PER_SIDE
        &&& self.num_ask_levels <= MAX_LEVELS_PER_SIDE
        &&& forall|i: int, j: int|
            0 <= i < j && j < self.num_ask_levels ==> self.ask_prices[i] < self.ask_prices[j]
    }

    /// 4,096-slot intrusive order-pool & free-list partition conservation invariant:
    /// `active_orders_count + free_list.len() == 4096`, disjoint, acyclic, covering all 4096 slots.
    #[verifier::opaque]
    pub open spec fn pool_inv(&self) -> bool {
        &&& self.orders.len() == MAX_ORDERS
        &&& (self.active_orders_count as nat) == spec_count_active(self.orders@, MAX_ORDERS as nat)
        &&& (self.active_orders_count as nat) + self.free_list@.len() == MAX_ORDERS
        &&& (self.free_list@.len() == 0 <==> self.free_order_head == SLOT_EMPTY)
        &&& (self.free_list@.len() > 0 ==> self.free_order_head as usize == self.free_list@[0])
        &&& forall|k: int| 0 <= k < self.free_list@.len() ==> {
            let s = #[trigger] self.free_list@[k];
            &&& s < MAX_ORDERS
            &&& !self.orders[s as int].is_active()
            &&& (k + 1 < self.free_list@.len() ==> self.orders[s as int].next_idx as usize == self.free_list@[k + 1])
            &&& (k + 1 == self.free_list@.len() ==> self.orders[s as int].next_idx == SLOT_EMPTY)
        }
        &&& forall|i: int, j: int|
            0 <= i < j && j < self.free_list@.len() ==> self.free_list@[i] != self.free_list@[j]
        &&& forall|s: int| 0 <= s < MAX_ORDERS ==>
            (#[trigger] self.orders[s].is_active()
                <==> !self.free_list@.contains(s as usize))
    }

    /// `0xFFFE` tombstone open-addressing lookup table soundness & probe-chain reachability invariant.
    #[verifier::opaque]
    pub open spec fn lookup_inv(&self) -> bool {
        &&& self.order_lookup.len() == MAX_ORDERS
        // 1. Every non-empty, non-tombstone table entry points to an active slot and matches `slot_to_table`.
        &&& forall|t: int| 0 <= t < MAX_ORDERS ==> {
            let entry = #[trigger] self.order_lookup[t];
            entry == SLOT_EMPTY || entry == SLOT_TOMBSTONE || (
                (entry as usize) < MAX_ORDERS
                && self.orders[entry as int].is_active()
                && self.slot_to_table@.dom().contains(entry as usize)
                && self.slot_to_table@[entry as usize] == t as usize
            )
        }
        // 2. Every active slot is mapped by `slot_to_table` to a table slot holding it,
        //    and its linear-probe chain from `hash(order_id)` contains NO `SLOT_EMPTY` before it.
        &&& forall|s: usize| s < MAX_ORDERS ==> (
            #[trigger] self.orders[s as int].is_active() <==> self.slot_to_table@.dom().contains(s)
        )
        &&& forall|s: usize| #[trigger] self.slot_to_table@.dom().contains(s) ==> {
            let t = self.slot_to_table@[s];
            let h = spec_hash_order_id(self.orders[s as int].order_id);
            &&& s < MAX_ORDERS
            &&& t < MAX_ORDERS
            &&& self.orders[s as int].is_active()
            &&& self.order_lookup[t as int] == s as u16
            &&& spec_probe_chain_ok(self.order_lookup@, h, t)
        }
        // 3. Active orders have unique `order_id`s.
        &&& forall|s1: int, s2: int|
            0 <= s1 < MAX_ORDERS && 0 <= s2 < MAX_ORDERS && s1 != s2
                && self.orders[s1].is_active() && self.orders[s2].is_active()
            ==> self.orders[s1].order_id != self.orders[s2].order_id
    }

    /// Full combined `LOBStateArena` invariant.
    pub open spec fn inv(&self) -> bool {
        self.levels_inv() && self.pool_inv() && self.lookup_inv() && self.orders.len() == MAX_ORDERS
    }

    /// Constructs a freshly initialized 4,096-slot `VerifiedLobArena` satisfying `inv()`.
    pub fn new() -> (arena: Self)
        ensures
            arena.inv(),
            arena.active_orders_count == 0,
            arena.free_list@.len() == MAX_ORDERS,
            arena.num_bid_levels == 0,
            arena.num_ask_levels == 0,
    {
        let bid_prices = vec![0u32; MAX_LEVELS_PER_SIDE];
        let bid_volumes = vec![0u32; MAX_LEVELS_PER_SIDE];
        let bid_order_counts = vec![0u16; MAX_LEVELS_PER_SIDE];
        let ask_prices = vec![0u32; MAX_LEVELS_PER_SIDE];
        let ask_volumes = vec![0u32; MAX_LEVELS_PER_SIDE];
        let ask_order_counts = vec![0u16; MAX_LEVELS_PER_SIDE];

        let mut orders: Vec<OrderSlot> = Vec::with_capacity(MAX_ORDERS);
        let mut i: usize = 0;
        while i < MAX_ORDERS
            invariant
                0 <= i <= MAX_ORDERS,
                orders.len() == i,
                forall|k: int| 0 <= k < i ==> {
                    &&& !orders[k].is_active()
                    &&& (k + 1 < MAX_ORDERS ==> orders[k].next_idx == (k + 1) as u16)
                    &&& (k + 1 == MAX_ORDERS ==> orders[k].next_idx == SLOT_EMPTY)
                },
            decreases MAX_ORDERS - i,
        {
            let next_idx: u16 = if i + 1 < MAX_ORDERS { (i + 1) as u16 } else { SLOT_EMPTY };
            let slot_entry = OrderSlot {
                order_id: 0,
                price: 0,
                volume: 0,
                side: 0,
                flags: 0,
                next_idx,
            };
            proof {
                lemma_flags_active_value(slot_entry);
            }
            orders.push(slot_entry);
            i = i + 1;
        }

        let order_lookup = vec![SLOT_EMPTY; MAX_ORDERS];
        let ghost free_list = Seq::new(MAX_ORDERS as nat, |k: int| k as usize);
        let ghost slot_to_table = Map::<usize, usize>::empty();

        proof {
            lemma_count_active_zero_all_inactive(orders@, MAX_ORDERS as nat);
            assert forall|s: int| 0 <= s < MAX_ORDERS implies #[trigger] free_list.contains(s as usize) by {
                assert(free_list[s] == s as usize);
            };
        }

        let arena = Self {
            bid_prices,
            bid_volumes,
            bid_order_counts,
            num_bid_levels: 0,
            ask_prices,
            ask_volumes,
            ask_order_counts,
            num_ask_levels: 0,
            orders,
            order_lookup,
            free_order_head: 0,
            active_orders_count: 0,
            free_list: Ghost(free_list),
            slot_to_table: Ghost(slot_to_table),
        };
        proof {
            reveal(VerifiedLobArena::pool_inv);
            reveal(VerifiedLobArena::lookup_inv);
        }
        arena
    }

    /// Sound & complete `0xFFFE`-tombstone-aware open-addressing lookup.
    /// Proves `find_order_slot(order_id) == Some(s)` iff slot `s` is active with `orders[s].order_id == order_id`.
    #[verifier::loop_isolation(false)]
    pub fn find_order_slot(&self, order_id: u64) -> (res: Option<usize>)
        requires
            self.inv(),
        ensures
            match res {
                Some(s) => s < MAX_ORDERS && self.orders[s as int].is_active()
                    && self.orders[s as int].order_id == order_id,
                None => forall|s: int| 0 <= s < MAX_ORDERS && self.orders[s].is_active()
                    ==> self.orders[s].order_id != order_id,
            },
    {
        proof {
            reveal(VerifiedLobArena::lookup_inv);
        }
        let hash = hash_order_id(order_id);
        let mut probe: usize = 0;
        while probe < MAX_ORDERS
            invariant
                hash == spec_hash_order_id(order_id),
                hash < MAX_ORDERS,
                0 <= probe <= MAX_ORDERS,
                forall|p: nat| p < probe as nat ==> {
                    let idx = #[trigger] probe_idx(hash, p);
                    let entry = self.order_lookup[idx as int];
                    &&& entry != SLOT_EMPTY
                    &&& (entry != SLOT_TOMBSTONE ==> self.orders[entry as int].order_id != order_id)
                },
            decreases MAX_ORDERS - probe,
        {
            proof {
                lemma_probe_mask_eq(hash, probe);
            }
            let idx = (hash + probe) & ORDER_MASK;
            let slot = self.order_lookup[idx];
            if slot == SLOT_EMPTY {
                proof {
                    reveal(spec_probe_chain_ok);
                    assert forall|s: int| 0 <= s < MAX_ORDERS && self.orders[s].is_active()
                        implies self.orders[s].order_id != order_id by {
                        if self.orders[s].order_id == order_id {
                            let su = s as usize;
                            assert(self.slot_to_table@.dom().contains(su));
                            let t = self.slot_to_table@[su];
                            assert(self.order_lookup[t as int] == su as u16);
                            assert(t != idx);
                            assert forall|q: nat| q < probe as nat implies probe_idx(hash, q) != t by {
                                if probe_idx(hash, q) == t {
                                    assert(self.order_lookup[t as int] == su as u16);
                                    assert(self.orders[su as int].order_id != order_id);
                                }
                            };
                            assert(self.order_lookup[probe_idx(hash, probe as nat) as int] != SLOT_EMPTY);
                        }
                    };
                }
                return None;
            }
            if slot != SLOT_TOMBSTONE {
                let s = slot as usize;
                if s < MAX_ORDERS {
                    proof {
                        lemma_flags_active_value(self.orders[s as int]);
                    }
                    if (self.orders[s].flags & FLAG_ACTIVE) != 0
                        && self.orders[s].order_id == order_id
                    {
                        return Some(s);
                    }
                }
            }
            probe = probe + 1;
        }
        proof {
            assert forall|s: int| 0 <= s < MAX_ORDERS && self.orders[s].is_active()
                implies self.orders[s].order_id != order_id by {
                if self.orders[s].order_id == order_id {
                    let su = s as usize;
                    assert(self.slot_to_table@.dom().contains(su));
                    let t = self.slot_to_table@[su];
                    lemma_probe_bijection(hash, t);
                    let p = choose|p: nat| p < MAX_ORDERS && probe_idx(hash, p) == t;
                    assert(self.order_lookup[t as int] == su as u16);
                    assert(self.orders[su as int].order_id != order_id);
                }
            };
        }
        None
    }

    /// Inserts active slot `slot` (with fresh `order_id`) into `order_lookup` reusing the first
    /// `0xFFFE` tombstone or first `0xFFFF` empty slot along the linear-probe chain.
    #[verifier::loop_isolation(false)]
    fn insert_order_slot(&mut self, order_id: u64, slot: usize)
        requires
            old(self).levels_inv(),
            old(self).orders.len() == MAX_ORDERS,
            old(self).order_lookup.len() == MAX_ORDERS,
            slot < MAX_ORDERS,
            old(self).orders[slot as int].is_active(),
            old(self).orders[slot as int].order_id == order_id,
            !old(self).slot_to_table@.dom().contains(slot),
            old(self).active_orders_count <= MAX_ORDERS as u16,
            (old(self).active_orders_count as nat) == spec_count_active(old(self).orders@, MAX_ORDERS as nat),
            // Table currently holds every OTHER active slot cleanly, and `slot` is not yet in table.
            forall|t: int| 0 <= t < MAX_ORDERS ==> {
                let entry = #[trigger] old(self).order_lookup[t];
                entry == SLOT_EMPTY || entry == SLOT_TOMBSTONE || (
                    (entry as usize) < MAX_ORDERS
                    && (entry as usize) != slot
                    && old(self).orders[entry as int].is_active()
                    && old(self).slot_to_table@.dom().contains(entry as usize)
                    && old(self).slot_to_table@[entry as usize] == t as usize
                )
            },
            forall|s: usize| s < MAX_ORDERS && s != slot ==> (
                #[trigger] old(self).orders[s as int].is_active() <==> old(self).slot_to_table@.dom().contains(s)
            ),
            forall|s: usize| #[trigger] old(self).slot_to_table@.dom().contains(s) ==> {
                let t = old(self).slot_to_table@[s];
                let h = spec_hash_order_id(old(self).orders[s as int].order_id);
                &&& s < MAX_ORDERS
                &&& s != slot
                &&& t < MAX_ORDERS
                &&& old(self).orders[s as int].is_active()
                &&& old(self).order_lookup[t as int] == s as u16
                &&& spec_probe_chain_ok(old(self).order_lookup@, h, t)
            },
            forall|s1: int, s2: int|
                0 <= s1 < MAX_ORDERS && 0 <= s2 < MAX_ORDERS && s1 != s2
                    && old(self).orders[s1].is_active() && old(self).orders[s2].is_active()
                ==> old(self).orders[s1].order_id != old(self).orders[s2].order_id,
            exists|t_free: int| 0 <= t_free < MAX_ORDERS
                && (old(self).order_lookup[t_free] == SLOT_EMPTY || old(self).order_lookup[t_free] == SLOT_TOMBSTONE),
        ensures
            final(self).levels_inv(),
            final(self).orders == old(self).orders,
            final(self).free_order_head == old(self).free_order_head,
            final(self).active_orders_count == old(self).active_orders_count,
            final(self).free_list == old(self).free_list,
            final(self).lookup_inv(),
    {
        let hash = hash_order_id(order_id);
        let mut first_tombstone: Option<usize> = None;
        let ghost mut tomb_probe: nat = 0;

        let mut probe: usize = 0;
        while probe < MAX_ORDERS
            invariant
                0 <= probe <= MAX_ORDERS,
                hash == spec_hash_order_id(order_id),
                hash < MAX_ORDERS,
                self.order_lookup.len() == MAX_ORDERS,
                self.order_lookup == old(self).order_lookup,
                self.orders == old(self).orders,
                self.slot_to_table == old(self).slot_to_table,
                forall|p: nat| p < probe as nat ==>
                    #[trigger] self.order_lookup[probe_idx(hash, p) as int] != SLOT_EMPTY,
                match first_tombstone {
                    None => forall|p: nat| p < probe as nat ==>
                        #[trigger] self.order_lookup[probe_idx(hash, p) as int] != SLOT_TOMBSTONE,
                    Some(ti) => ti < MAX_ORDERS
                        && tomb_probe < probe as nat
                        && probe_idx(hash, tomb_probe) == ti
                        && self.order_lookup[ti as int] == SLOT_TOMBSTONE,
                },
            decreases MAX_ORDERS - probe,
        {
            proof {
                lemma_probe_mask_eq(hash, probe);
            }
            let idx = (hash + probe) & ORDER_MASK;
            let existing = self.order_lookup[idx];
            if existing == SLOT_EMPTY {
                let target: usize;
                let ghost target_probe: nat;
                match first_tombstone {
                    Some(ti) => {
                        target = ti;
                        proof {
                            target_probe = tomb_probe;
                        }
                    }
                    None => {
                        target = idx;
                        proof {
                            target_probe = probe as nat;
                        }
                    }
                }
                self.order_lookup.set(target, slot as u16);
                self.slot_to_table = Ghost(self.slot_to_table@.insert(slot, target));
                proof {
                    reveal(VerifiedLobArena::lookup_inv);
                    assert forall|s: usize| #[trigger] self.slot_to_table@.dom().contains(s) implies {
                        let t = self.slot_to_table@[s];
                        let h = spec_hash_order_id(self.orders[s as int].order_id);
                        &&& s < MAX_ORDERS
                        &&& t < MAX_ORDERS
                        &&& self.orders[s as int].is_active()
                        &&& self.order_lookup[t as int] == s as u16
                        &&& spec_probe_chain_ok(self.order_lookup@, h, t)
                    } by {
                        if s == slot {
                            reveal(spec_probe_chain_ok);
                            assert(self.slot_to_table@[s] == target);
                            assert(probe_idx(hash, target_probe) == target);
                            assert forall|p: nat| p < MAX_ORDERS
                                && (forall|q: nat| q < p ==> probe_idx(hash, q) != target)
                                && probe_idx(hash, p) != target
                                implies #[trigger] self.order_lookup[probe_idx(hash, p) as int] != SLOT_EMPTY by {
                                if p >= target_probe {
                                    if p == target_probe {
                                        assert(probe_idx(hash, p) == target);
                                    } else {
                                        assert(target_probe < p);
                                        assert(probe_idx(hash, target_probe) == target);
                                    }
                                } else {
                                    assert(p < probe as nat);
                                    assert(old(self).order_lookup[probe_idx(hash, p) as int] != SLOT_EMPTY);
                                }
                            };
                        } else {
                            assert(old(self).slot_to_table@.dom().contains(s));
                            let t = old(self).slot_to_table@[s];
                            let h = spec_hash_order_id(old(self).orders[s as int].order_id);
                            assert(old(self).order_lookup[target as int] == SLOT_EMPTY
                                || old(self).order_lookup[target as int] == SLOT_TOMBSTONE);
                            assert(old(self).order_lookup[t as int] == s as u16);
                            assert(t != target);
                            lemma_probe_chain_non_empty_write(old(self).order_lookup@, h, t, target, slot as u16);
                        }
                    };
                }
                return;
            }
            if existing == SLOT_TOMBSTONE {
                if first_tombstone.is_none() {
                    first_tombstone = Some(idx);
                    proof {
                        tomb_probe = probe as nat;
                    }
                }
            }
            probe = probe + 1;
        }

        // Table had no SLOT_EMPTY, so by pigeonhole precondition it MUST have had a tombstone.
        proof {
            let t_free = choose|t_free: int| 0 <= t_free < MAX_ORDERS
                && (old(self).order_lookup[t_free] == SLOT_EMPTY || old(self).order_lookup[t_free] == SLOT_TOMBSTONE);
            lemma_probe_bijection(hash, t_free as usize);
            let p_free = choose|p: nat| p < MAX_ORDERS && probe_idx(hash, p) == t_free as usize;
            assert(self.order_lookup[probe_idx(hash, p_free) as int] != SLOT_EMPTY);
            assert(self.order_lookup[t_free] == SLOT_TOMBSTONE);
            assert(first_tombstone.is_some());
        }
        if let Some(target) = first_tombstone {
            self.order_lookup.set(target, slot as u16);
            self.slot_to_table = Ghost(self.slot_to_table@.insert(slot, target));
            proof {
                reveal(VerifiedLobArena::lookup_inv);
                assert forall|s: usize| #[trigger] self.slot_to_table@.dom().contains(s) implies {
                    let t = self.slot_to_table@[s];
                    let h = spec_hash_order_id(self.orders[s as int].order_id);
                    &&& s < MAX_ORDERS
                    &&& t < MAX_ORDERS
                    &&& self.orders[s as int].is_active()
                    &&& self.order_lookup[t as int] == s as u16
                    &&& spec_probe_chain_ok(self.order_lookup@, h, t)
                } by {
                    if s == slot {
                        reveal(spec_probe_chain_ok);
                        assert(self.slot_to_table@[s] == target);
                        assert forall|p: nat| p < MAX_ORDERS
                            && (forall|q: nat| q < p ==> probe_idx(hash, q) != target)
                            && probe_idx(hash, p) != target
                            implies #[trigger] self.order_lookup[probe_idx(hash, p) as int] != SLOT_EMPTY by {
                            assert(old(self).order_lookup[probe_idx(hash, p) as int] != SLOT_EMPTY);
                        };
                    } else {
                        assert(old(self).slot_to_table@.dom().contains(s));
                        let t = old(self).slot_to_table@[s];
                        let h = spec_hash_order_id(old(self).orders[s as int].order_id);
                        assert(old(self).order_lookup[target as int] == SLOT_TOMBSTONE);
                        assert(old(self).order_lookup[t as int] == s as u16);
                        assert(t != target);
                        lemma_probe_chain_non_empty_write(old(self).order_lookup@, h, t, target, slot as u16);
                    }
                };
            }
        }
    }

    /// Removes `order_id` from `order_lookup` by writing `SLOT_TOMBSTONE (0xFFFE)`,
    /// preserving probe chains for every other active order.
    #[verifier::loop_isolation(false)]
    fn remove_order_slot_tombstone(&mut self, order_id: u64, slot: usize)
        requires
            old(self).inv(),
            slot < MAX_ORDERS,
            old(self).orders[slot as int].is_active(),
            old(self).orders[slot as int].order_id == order_id,
        ensures
            final(self).levels_inv(),
            final(self).orders == old(self).orders,
            final(self).free_order_head == old(self).free_order_head,
            final(self).active_orders_count == old(self).active_orders_count,
            final(self).free_list == old(self).free_list,
            final(self).order_lookup.len() == MAX_ORDERS,
            final(self).slot_to_table@ == old(self).slot_to_table@.remove(slot),
            forall|t: int| 0 <= t < MAX_ORDERS ==> {
                let entry = #[trigger] final(self).order_lookup[t];
                entry == SLOT_EMPTY || entry == SLOT_TOMBSTONE || (
                    (entry as usize) < MAX_ORDERS
                    && (entry as usize) != slot
                    && final(self).orders[entry as int].is_active()
                    && final(self).slot_to_table@.dom().contains(entry as usize)
                    && final(self).slot_to_table@[entry as usize] == t as usize
                )
            },
            forall|s: usize| #[trigger] final(self).slot_to_table@.dom().contains(s) ==> {
                let t = final(self).slot_to_table@[s];
                let h = spec_hash_order_id(final(self).orders[s as int].order_id);
                &&& s < MAX_ORDERS
                &&& s != slot
                &&& t < MAX_ORDERS
                &&& final(self).orders[s as int].is_active()
                &&& final(self).order_lookup[t as int] == s as u16
                &&& spec_probe_chain_ok(final(self).order_lookup@, h, t)
            },
    {
        proof {
            reveal(VerifiedLobArena::lookup_inv);
        }
        let hash = hash_order_id(order_id);
        let ghost target_t = self.slot_to_table@[slot];
        let mut probe: usize = 0;
        while probe < MAX_ORDERS
            invariant
                self.order_lookup == old(self).order_lookup,
                self.orders == old(self).orders,
                self.slot_to_table == old(self).slot_to_table,
                self.free_list == old(self).free_list,
                self.free_order_head == old(self).free_order_head,
                self.active_orders_count == old(self).active_orders_count,
                hash == spec_hash_order_id(order_id),
                hash < MAX_ORDERS,
                target_t == self.slot_to_table@[slot],
                target_t < MAX_ORDERS,
                self.order_lookup[target_t as int] == slot as u16,
                0 <= probe <= MAX_ORDERS,
                forall|p: nat| p < probe as nat ==> probe_idx(hash, p) != target_t,
            decreases MAX_ORDERS - probe,
        {
            proof {
                lemma_probe_mask_eq(hash, probe);
            }
            let idx = (hash + probe) & ORDER_MASK;
            let entry = self.order_lookup[idx];
            if entry == SLOT_EMPTY {
                proof {
                    reveal(spec_probe_chain_ok);
                    assert(idx != target_t);
                    assert(self.order_lookup[probe_idx(hash, probe as nat) as int] != SLOT_EMPTY);
                    assert(false);
                }
                return;
            }
            if entry == slot as u16 {
                proof {
                    assert(idx == target_t);
                }
                self.order_lookup.set(idx, SLOT_TOMBSTONE);
                self.slot_to_table = Ghost(self.slot_to_table@.remove(slot));
                proof {
                    assert forall|s: usize| #[trigger] self.slot_to_table@.dom().contains(s) implies {
                        let t = self.slot_to_table@[s];
                        let h = spec_hash_order_id(self.orders[s as int].order_id);
                        &&& s < MAX_ORDERS
                        &&& s != slot
                        &&& t < MAX_ORDERS
                        &&& self.orders[s as int].is_active()
                        &&& self.order_lookup[t as int] == s as u16
                        &&& spec_probe_chain_ok(self.order_lookup@, h, t)
                    } by {
                        assert(old(self).slot_to_table@.dom().contains(s));
                        let t = old(self).slot_to_table@[s];
                        let h = spec_hash_order_id(old(self).orders[s as int].order_id);
                        lemma_probe_chain_non_empty_write(old(self).order_lookup@, h, t, idx, SLOT_TOMBSTONE);
                    };
                }
                return;
            }
            probe = probe + 1;
        }
        proof {
            lemma_probe_bijection(hash, target_t);
            let p = choose|p: nat| p < MAX_ORDERS && probe_idx(hash, p) == target_t;
            assert(probe_idx(hash, p) != target_t);
            assert(false);
        }
    }

    /// Inserts or updates a price level while strictly preserving sortedness:
    /// `bid_prices` strictly descending, `ask_prices` strictly ascending.
    pub fn add_depth(&mut self, side: u8, price: u32, volume: u32)
        requires
            old(self).levels_inv(),
        ensures
            final(self).levels_inv(),
            final(self).orders == old(self).orders,
            final(self).order_lookup == old(self).order_lookup,
            final(self).free_order_head == old(self).free_order_head,
            final(self).active_orders_count == old(self).active_orders_count,
            final(self).free_list == old(self).free_list,
            final(self).slot_to_table == old(self).slot_to_table,
    {
        if side == SIDE_BID {
            let n = self.num_bid_levels;
            let mut pos: usize = 0;
            while pos < n && self.bid_prices[pos] > price
                invariant
                    self.levels_inv(),
                    n == self.num_bid_levels,
                    0 <= pos <= n,
                    self.bid_prices == old(self).bid_prices,
                    self.bid_volumes == old(self).bid_volumes,
                    self.bid_order_counts == old(self).bid_order_counts,
                    self.ask_prices == old(self).ask_prices,
                    self.ask_volumes == old(self).ask_volumes,
                    self.ask_order_counts == old(self).ask_order_counts,
                    self.num_ask_levels == old(self).num_ask_levels,
                    self.orders == old(self).orders,
                    self.order_lookup == old(self).order_lookup,
                    self.free_order_head == old(self).free_order_head,
                    self.active_orders_count == old(self).active_orders_count,
                    self.free_list == old(self).free_list,
                    self.slot_to_table == old(self).slot_to_table,
                    forall|k: int| 0 <= k < pos ==> self.bid_prices[k] > price,
                decreases n - pos,
            {
                pos = pos + 1;
            }
            if pos < n && self.bid_prices[pos] == price {
                let nv = self.bid_volumes[pos].saturating_add(volume);
                let nc = self.bid_order_counts[pos].saturating_add(1);
                self.bid_volumes.set(pos, nv);
                self.bid_order_counts.set(pos, nc);
                return;
            }
            if n < MAX_LEVELS_PER_SIDE {
                let mut j = n;
                while j > pos
                    invariant
                        self.bid_prices.len() == MAX_LEVELS_PER_SIDE,
                        self.bid_volumes.len() == MAX_LEVELS_PER_SIDE,
                        self.bid_order_counts.len() == MAX_LEVELS_PER_SIDE,
                        self.num_bid_levels == n,
                        n < MAX_LEVELS_PER_SIDE,
                        pos <= j <= n,
                        forall|k: int| 0 <= k < j ==> self.bid_prices[k] == old(self).bid_prices[k],
                        forall|k: int| j < k && k <= n ==> self.bid_prices[k] == old(self).bid_prices[k - 1],
                        forall|k: int| 0 <= k < pos ==> old(self).bid_prices[k] > price,
                        pos < n ==> old(self).bid_prices[pos as int] < price,
                        old(self).levels_inv(),
                        self.ask_prices == old(self).ask_prices,
                        self.ask_volumes == old(self).ask_volumes,
                        self.ask_order_counts == old(self).ask_order_counts,
                        self.num_ask_levels == old(self).num_ask_levels,
                        self.orders == old(self).orders,
                        self.order_lookup == old(self).order_lookup,
                        self.free_order_head == old(self).free_order_head,
                        self.active_orders_count == old(self).active_orders_count,
                        self.free_list == old(self).free_list,
                        self.slot_to_table == old(self).slot_to_table,
                    decreases j - pos,
                {
                    let p_prev = self.bid_prices[j - 1];
                    let v_prev = self.bid_volumes[j - 1];
                    let c_prev = self.bid_order_counts[j - 1];
                    self.bid_prices.set(j, p_prev);
                    self.bid_volumes.set(j, v_prev);
                    self.bid_order_counts.set(j, c_prev);
                    j = j - 1;
                }
                self.bid_prices.set(pos, price);
                self.bid_volumes.set(pos, volume);
                self.bid_order_counts.set(pos, 1);
                self.num_bid_levels = n + 1;
            }
        } else {
            let n = self.num_ask_levels;
            let mut pos: usize = 0;
            while pos < n && self.ask_prices[pos] < price
                invariant
                    self.levels_inv(),
                    n == self.num_ask_levels,
                    0 <= pos <= n,
                    self.bid_prices == old(self).bid_prices,
                    self.bid_volumes == old(self).bid_volumes,
                    self.bid_order_counts == old(self).bid_order_counts,
                    self.num_bid_levels == old(self).num_bid_levels,
                    self.ask_prices == old(self).ask_prices,
                    self.ask_volumes == old(self).ask_volumes,
                    self.ask_order_counts == old(self).ask_order_counts,
                    self.orders == old(self).orders,
                    self.order_lookup == old(self).order_lookup,
                    self.free_order_head == old(self).free_order_head,
                    self.active_orders_count == old(self).active_orders_count,
                    self.free_list == old(self).free_list,
                    self.slot_to_table == old(self).slot_to_table,
                    forall|k: int| 0 <= k < pos ==> self.ask_prices[k] < price,
                decreases n - pos,
            {
                pos = pos + 1;
            }
            if pos < n && self.ask_prices[pos] == price {
                let nv = self.ask_volumes[pos].saturating_add(volume);
                let nc = self.ask_order_counts[pos].saturating_add(1);
                self.ask_volumes.set(pos, nv);
                self.ask_order_counts.set(pos, nc);
                return;
            }
            if n < MAX_LEVELS_PER_SIDE {
                let mut j = n;
                while j > pos
                    invariant
                        self.ask_prices.len() == MAX_LEVELS_PER_SIDE,
                        self.ask_volumes.len() == MAX_LEVELS_PER_SIDE,
                        self.ask_order_counts.len() == MAX_LEVELS_PER_SIDE,
                        self.num_ask_levels == n,
                        n < MAX_LEVELS_PER_SIDE,
                        pos <= j <= n,
                        forall|k: int| 0 <= k < j ==> self.ask_prices[k] == old(self).ask_prices[k],
                        forall|k: int| j < k && k <= n ==> self.ask_prices[k] == old(self).ask_prices[k - 1],
                        forall|k: int| 0 <= k < pos ==> old(self).ask_prices[k] < price,
                        pos < n ==> old(self).ask_prices[pos as int] > price,
                        old(self).levels_inv(),
                        self.bid_prices == old(self).bid_prices,
                        self.bid_volumes == old(self).bid_volumes,
                        self.bid_order_counts == old(self).bid_order_counts,
                        self.num_bid_levels == old(self).num_bid_levels,
                        self.orders == old(self).orders,
                        self.order_lookup == old(self).order_lookup,
                        self.free_order_head == old(self).free_order_head,
                        self.active_orders_count == old(self).active_orders_count,
                        self.free_list == old(self).free_list,
                        self.slot_to_table == old(self).slot_to_table,
                    decreases j - pos,
                {
                    let p_prev = self.ask_prices[j - 1];
                    let v_prev = self.ask_volumes[j - 1];
                    let c_prev = self.ask_order_counts[j - 1];
                    self.ask_prices.set(j, p_prev);
                    self.ask_volumes.set(j, v_prev);
                    self.ask_order_counts.set(j, c_prev);
                    j = j - 1;
                }
                self.ask_prices.set(pos, price);
                self.ask_volumes.set(pos, volume);
                self.ask_order_counts.set(pos, 1);
                self.num_ask_levels = n + 1;
            }
        }
    }

    /// Removes depth at `(side, price)` while strictly preserving price-level sortedness.
    pub fn remove_depth(&mut self, side: u8, price: u32, volume: u32, order_fully_removed: bool)
        requires
            old(self).levels_inv(),
        ensures
            final(self).levels_inv(),
            final(self).orders == old(self).orders,
            final(self).order_lookup == old(self).order_lookup,
            final(self).free_order_head == old(self).free_order_head,
            final(self).active_orders_count == old(self).active_orders_count,
            final(self).free_list == old(self).free_list,
            final(self).slot_to_table == old(self).slot_to_table,
    {
        if side == SIDE_BID {
            let n = self.num_bid_levels;
            let mut i: usize = 0;
            while i < n
                invariant
                    self.levels_inv(),
                    old(self).levels_inv(),
                    n == self.num_bid_levels,
                    0 <= i <= n,
                    self.bid_prices == old(self).bid_prices,
                    self.bid_volumes == old(self).bid_volumes,
                    self.bid_order_counts == old(self).bid_order_counts,
                    self.ask_prices == old(self).ask_prices,
                    self.ask_volumes == old(self).ask_volumes,
                    self.ask_order_counts == old(self).ask_order_counts,
                    self.num_ask_levels == old(self).num_ask_levels,
                    self.orders == old(self).orders,
                    self.order_lookup == old(self).order_lookup,
                    self.free_order_head == old(self).free_order_head,
                    self.active_orders_count == old(self).active_orders_count,
                    self.free_list == old(self).free_list,
                    self.slot_to_table == old(self).slot_to_table,
                decreases n - i,
            {
                if self.bid_prices[i] == price {
                    if self.bid_volumes[i] <= volume {
                        let mut j = i;
                        while j + 1 < n
                            invariant
                                self.bid_prices.len() == MAX_LEVELS_PER_SIDE,
                                self.bid_volumes.len() == MAX_LEVELS_PER_SIDE,
                                self.bid_order_counts.len() == MAX_LEVELS_PER_SIDE,
                                self.num_bid_levels == n,
                                i <= j < n,
                                n <= MAX_LEVELS_PER_SIDE,
                                forall|k: int| 0 <= k < i ==> self.bid_prices[k] == old(self).bid_prices[k],
                                forall|k: int| i <= k < j ==> self.bid_prices[k] == old(self).bid_prices[k + 1],
                                forall|k: int| j < k && k < n ==> self.bid_prices[k] == old(self).bid_prices[k],
                                old(self).levels_inv(),
                                self.ask_prices == old(self).ask_prices,
                                self.ask_volumes == old(self).ask_volumes,
                                self.ask_order_counts == old(self).ask_order_counts,
                                self.num_ask_levels == old(self).num_ask_levels,
                                self.orders == old(self).orders,
                                self.order_lookup == old(self).order_lookup,
                                self.free_order_head == old(self).free_order_head,
                                self.active_orders_count == old(self).active_orders_count,
                                self.free_list == old(self).free_list,
                                self.slot_to_table == old(self).slot_to_table,
                            decreases n - 1 - j,
                        {
                            let pn = self.bid_prices[j + 1];
                            let vn = self.bid_volumes[j + 1];
                            let cn = self.bid_order_counts[j + 1];
                            self.bid_prices.set(j, pn);
                            self.bid_volumes.set(j, vn);
                            self.bid_order_counts.set(j, cn);
                            j = j + 1;
                        }
                        let new_n = n - 1;
                        self.num_bid_levels = new_n;
                        self.bid_prices.set(new_n, 0);
                        self.bid_volumes.set(new_n, 0);
                        self.bid_order_counts.set(new_n, 0);
                    } else {
                        let nv = self.bid_volumes[i] - volume;
                        self.bid_volumes.set(i, nv);
                        if order_fully_removed {
                            let nc = self.bid_order_counts[i].saturating_sub(1);
                            self.bid_order_counts.set(i, nc);
                        }
                    }
                    return;
                }
                i = i + 1;
            }
        } else {
            let n = self.num_ask_levels;
            let mut i: usize = 0;
            while i < n
                invariant
                    self.levels_inv(),
                    old(self).levels_inv(),
                    n == self.num_ask_levels,
                    0 <= i <= n,
                    self.bid_prices == old(self).bid_prices,
                    self.bid_volumes == old(self).bid_volumes,
                    self.bid_order_counts == old(self).bid_order_counts,
                    self.num_bid_levels == old(self).num_bid_levels,
                    self.ask_prices == old(self).ask_prices,
                    self.ask_volumes == old(self).ask_volumes,
                    self.ask_order_counts == old(self).ask_order_counts,
                    self.orders == old(self).orders,
                    self.order_lookup == old(self).order_lookup,
                    self.free_order_head == old(self).free_order_head,
                    self.active_orders_count == old(self).active_orders_count,
                    self.free_list == old(self).free_list,
                    self.slot_to_table == old(self).slot_to_table,
                decreases n - i,
            {
                if self.ask_prices[i] == price {
                    if self.ask_volumes[i] <= volume {
                        let mut j = i;
                        while j + 1 < n
                            invariant
                                self.ask_prices.len() == MAX_LEVELS_PER_SIDE,
                                self.ask_volumes.len() == MAX_LEVELS_PER_SIDE,
                                self.ask_order_counts.len() == MAX_LEVELS_PER_SIDE,
                                self.num_ask_levels == n,
                                i <= j < n,
                                n <= MAX_LEVELS_PER_SIDE,
                                forall|k: int| 0 <= k < i ==> self.ask_prices[k] == old(self).ask_prices[k],
                                forall|k: int| i <= k < j ==> self.ask_prices[k] == old(self).ask_prices[k + 1],
                                forall|k: int| j < k && k < n ==> self.ask_prices[k] == old(self).ask_prices[k],
                                old(self).levels_inv(),
                                self.bid_prices == old(self).bid_prices,
                                self.bid_volumes == old(self).bid_volumes,
                                self.bid_order_counts == old(self).bid_order_counts,
                                self.num_bid_levels == old(self).num_bid_levels,
                                self.orders == old(self).orders,
                                self.order_lookup == old(self).order_lookup,
                                self.free_order_head == old(self).free_order_head,
                                self.active_orders_count == old(self).active_orders_count,
                                self.free_list == old(self).free_list,
                                self.slot_to_table == old(self).slot_to_table,
                            decreases n - 1 - j,
                        {
                            let pn = self.ask_prices[j + 1];
                            let vn = self.ask_volumes[j + 1];
                            let cn = self.ask_order_counts[j + 1];
                            self.ask_prices.set(j, pn);
                            self.ask_volumes.set(j, vn);
                            self.ask_order_counts.set(j, cn);
                            j = j + 1;
                        }
                        let new_n = n - 1;
                        self.num_ask_levels = new_n;
                        self.ask_prices.set(new_n, 0);
                        self.ask_volumes.set(new_n, 0);
                        self.ask_order_counts.set(new_n, 0);
                    } else {
                        let nv = self.ask_volumes[i] - volume;
                        self.ask_volumes.set(i, nv);
                        if order_fully_removed {
                            let nc = self.ask_order_counts[i].saturating_sub(1);
                            self.ask_order_counts.set(i, nc);
                        }
                    }
                    return;
                }
                i = i + 1;
            }
        }
    }

    /// Pigeonhole lemma: if fewer than 4096 table slots hold active orders, there exists an
    /// `SLOT_EMPTY` or `SLOT_TOMBSTONE` entry in `order_lookup`.
    proof fn lemma_exists_free_lookup_slot(&self, extra_active: usize)
        requires
            self.order_lookup.len() == MAX_ORDERS,
            self.orders.len() == MAX_ORDERS,
            extra_active < MAX_ORDERS,
            !self.slot_to_table@.dom().contains(extra_active),
            forall|t: int| 0 <= t < MAX_ORDERS ==> {
                let entry = #[trigger] self.order_lookup[t];
                entry == SLOT_EMPTY || entry == SLOT_TOMBSTONE || (
                    (entry as usize) < MAX_ORDERS
                    && (entry as usize) != extra_active
                    && self.slot_to_table@.dom().contains(entry as usize)
                    && self.slot_to_table@[entry as usize] == t as usize
                )
            },
        ensures
            exists|t_free: int| 0 <= t_free < MAX_ORDERS
                && (self.order_lookup[t_free] == SLOT_EMPTY || self.order_lookup[t_free] == SLOT_TOMBSTONE),
    {
        if forall|t: int| 0 <= t < MAX_ORDERS ==>
            self.order_lookup[t] != SLOT_EMPTY && self.order_lookup[t] != SLOT_TOMBSTONE
        {
            let f = |t: int| self.order_lookup[t] as int;
            let dom_set: Set<int> = vstd::set_lib::set_int_range(0, MAX_ORDERS as int);
            let codom_set: Set<int> = dom_set.remove(extra_active as int);
            vstd::set_lib::lemma_int_range(0, MAX_ORDERS as int);
            assert(dom_set.contains(extra_active as int));
            let img: Set<int> = dom_set.map(f);
            assert forall|x: int, y: int| dom_set.contains(x) && dom_set.contains(y) && f(x) == f(y)
                implies x == y by {
                let ex = self.order_lookup[x] as usize;
                assert(self.slot_to_table@[ex] == x as usize);
                assert(self.slot_to_table@[ex] == y as usize);
            };
            vstd::set_lib::lemma_map_size(dom_set, img, f);
            assert(img.subset_of(codom_set)) by {
                assert forall|y: int| img.contains(y) implies codom_set.contains(y) by {
                    let x = choose|x: int| dom_set.contains(x) && f(x) == y;
                    let ex = self.order_lookup[x] as usize;
                    assert(ex < MAX_ORDERS && ex != extra_active);
                };
            };
            vstd::set_lib::lemma_len_subset(img, codom_set);
            assert(codom_set.len() == dom_set.len() - 1);
            assert(false);
        }
    }

    /// Standalone helper proving `pool_inv` after popping `slot = old_free[0]` and activating it.
    proof fn lemma_pool_after_pop(
        old_orders: Seq<OrderSlot>,
        new_orders: Seq<OrderSlot>,
        old_free: Seq<usize>,
        new_free: Seq<usize>,
        slot: usize,
        old_active_count: u16,
        new_active_count: u16,
        new_head: u16,
    )
        requires
            old_orders.len() == MAX_ORDERS,
            slot < MAX_ORDERS,
            old_free.len() > 0,
            old_free[0] == slot,
            new_free == old_free.subrange(1, old_free.len() as int),
            new_orders == old_orders.update(slot as int, new_orders[slot as int]),
            !old_orders[slot as int].is_active(),
            new_orders[slot as int].is_active(),
            (old_active_count as nat) == spec_count_active(old_orders, MAX_ORDERS as nat),
            (old_active_count as nat) + old_free.len() == MAX_ORDERS,
            new_active_count == old_active_count + 1,
            new_head == old_orders[slot as int].next_idx,
            forall|k: int| 0 <= k < old_free.len() ==> {
                let s = #[trigger] old_free[k];
                &&& s < MAX_ORDERS
                &&& !old_orders[s as int].is_active()
                &&& (k + 1 < old_free.len() ==> old_orders[s as int].next_idx as usize == old_free[k + 1])
                &&& (k + 1 == old_free.len() ==> old_orders[s as int].next_idx == SLOT_EMPTY)
            },
            forall|i: int, j: int|
                0 <= i < j && j < old_free.len() ==> old_free[i] != old_free[j],
            forall|s: int| 0 <= s < MAX_ORDERS ==>
                (#[trigger] old_orders[s].is_active() <==> !old_free.contains(s as usize)),
        ensures
            (new_active_count as nat) == spec_count_active(new_orders, MAX_ORDERS as nat),
            (new_active_count as nat) + new_free.len() == MAX_ORDERS,
            (new_free.len() == 0 <==> new_head == SLOT_EMPTY),
            (new_free.len() > 0 ==> new_head as usize == new_free[0]),
            forall|k: int| 0 <= k < new_free.len() ==> {
                let s = #[trigger] new_free[k];
                &&& s < MAX_ORDERS
                &&& !new_orders[s as int].is_active()
                &&& (k + 1 < new_free.len() ==> new_orders[s as int].next_idx as usize == new_free[k + 1])
                &&& (k + 1 == new_free.len() ==> new_orders[s as int].next_idx == SLOT_EMPTY)
            },
            forall|i: int, j: int|
                0 <= i < j && j < new_free.len() ==> new_free[i] != new_free[j],
            forall|s: int| 0 <= s < MAX_ORDERS ==>
                (#[trigger] new_orders[s].is_active() <==> !new_free.contains(s as usize)),
    {
        lemma_count_active_update(old_orders, slot as int, new_orders[slot as int], MAX_ORDERS as nat);
        assert forall|k: int| 0 <= k < new_free.len() implies {
            let s = #[trigger] new_free[k];
            &&& s < MAX_ORDERS
            &&& s != slot
            &&& !new_orders[s as int].is_active()
            &&& (k + 1 < new_free.len() ==> new_orders[s as int].next_idx as usize == new_free[k + 1])
            &&& (k + 1 == new_free.len() ==> new_orders[s as int].next_idx == SLOT_EMPTY)
        } by {
            assert(old_free[k + 1] == new_free[k]);
            assert(old_free[k + 1] != old_free[0]);
        };
        assert forall|s: int| 0 <= s < MAX_ORDERS implies
            (#[trigger] new_orders[s].is_active() <==> !new_free.contains(s as usize)) by {
            if s == slot as int {
                if new_free.contains(slot) {
                    let k = choose|k: int| 0 <= k < new_free.len() && new_free[k] == slot;
                    assert(old_free[k + 1] == old_free[0]);
                }
            } else {
                if !old_orders[s].is_active() {
                    let k = choose|k: int| 0 <= k < old_free.len() && old_free[k] == s as usize;
                    assert(k > 0);
                    assert(new_free[k - 1] == s as usize);
                } else {
                    if new_free.contains(s as usize) {
                        let k = choose|k: int| 0 <= k < new_free.len() && new_free[k] == s as usize;
                        assert(old_free[k + 1] == s as usize);
                    }
                }
            }
        };
    }

    /// Standalone helper proving `pool_inv` after clearing active `slot` and pushing it to `free_list`.
    proof fn lemma_pool_after_push(
        old_orders: Seq<OrderSlot>,
        new_orders: Seq<OrderSlot>,
        old_free: Seq<usize>,
        new_free: Seq<usize>,
        slot: usize,
        old_active_count: u16,
        new_active_count: u16,
        old_head: u16,
    )
        requires
            old_orders.len() == MAX_ORDERS,
            slot < MAX_ORDERS,
            old_active_count > 0,
            new_active_count == old_active_count - 1,
            new_free == seq![slot] + old_free,
            new_orders == old_orders.update(slot as int, new_orders[slot as int]),
            old_orders[slot as int].is_active(),
            !new_orders[slot as int].is_active(),
            new_orders[slot as int].next_idx == old_head,
            (old_active_count as nat) == spec_count_active(old_orders, MAX_ORDERS as nat),
            (old_active_count as nat) + old_free.len() == MAX_ORDERS,
            (old_free.len() == 0 <==> old_head == SLOT_EMPTY),
            (old_free.len() > 0 ==> old_head as usize == old_free[0]),
            forall|k: int| 0 <= k < old_free.len() ==> {
                let s = #[trigger] old_free[k];
                &&& s < MAX_ORDERS
                &&& !old_orders[s as int].is_active()
                &&& (k + 1 < old_free.len() ==> old_orders[s as int].next_idx as usize == old_free[k + 1])
                &&& (k + 1 == old_free.len() ==> old_orders[s as int].next_idx == SLOT_EMPTY)
            },
            forall|i: int, j: int|
                0 <= i < j && j < old_free.len() ==> old_free[i] != old_free[j],
            forall|s: int| 0 <= s < MAX_ORDERS ==>
                (#[trigger] old_orders[s].is_active() <==> !old_free.contains(s as usize)),
        ensures
            (new_active_count as nat) == spec_count_active(new_orders, MAX_ORDERS as nat),
            (new_active_count as nat) + new_free.len() == MAX_ORDERS,
            (new_free.len() == 0 <==> (slot as u16) == SLOT_EMPTY),
            (new_free.len() > 0 ==> slot == new_free[0]),
            forall|k: int| 0 <= k < new_free.len() ==> {
                let s = #[trigger] new_free[k];
                &&& s < MAX_ORDERS
                &&& !new_orders[s as int].is_active()
                &&& (k + 1 < new_free.len() ==> new_orders[s as int].next_idx as usize == new_free[k + 1])
                &&& (k + 1 == new_free.len() ==> new_orders[s as int].next_idx == SLOT_EMPTY)
            },
            forall|i: int, j: int|
                0 <= i < j && j < new_free.len() ==> new_free[i] != new_free[j],
            forall|s: int| 0 <= s < MAX_ORDERS ==>
                (#[trigger] new_orders[s].is_active() <==> !new_free.contains(s as usize)),
    {
        lemma_count_active_update(old_orders, slot as int, new_orders[slot as int], MAX_ORDERS as nat);
        assert(!old_free.contains(slot));
        assert forall|k: int| 0 <= k < new_free.len() implies {
            let s = #[trigger] new_free[k];
            &&& s < MAX_ORDERS
            &&& !new_orders[s as int].is_active()
            &&& (k + 1 < new_free.len() ==> new_orders[s as int].next_idx as usize == new_free[k + 1])
            &&& (k + 1 == new_free.len() ==> new_orders[s as int].next_idx == SLOT_EMPTY)
        } by {
            if k == 0 {
                assert(new_free[0] == slot);
                if new_free.len() > 1 {
                    assert(new_free[1] == old_free[0]);
                }
            } else {
                assert(old_free[k - 1] == new_free[k]);
                assert(old_free[k - 1] != slot);
                if k + 1 < new_free.len() {
                    assert(new_free[k + 1] == old_free[k]);
                }
            }
        };
        assert forall|i: int, j: int| 0 <= i < j && j < new_free.len() implies new_free[i] != new_free[j] by {
            if i == 0 {
                assert(new_free[0] == slot);
                assert(new_free[j] == old_free[j - 1]);
            } else {
                assert(new_free[i] == old_free[i - 1]);
                assert(new_free[j] == old_free[j - 1]);
            }
        };
        assert forall|x: int| 0 <= x < MAX_ORDERS implies
            (#[trigger] new_orders[x].is_active() <==> !new_free.contains(x as usize)) by {
            if x == slot as int {
                assert(new_free[0] == slot);
            } else {
                if !old_orders[x].is_active() {
                    let k = choose|k: int| 0 <= k < old_free.len() && old_free[k] == x as usize;
                    assert(new_free[k + 1] == x as usize);
                } else {
                    if new_free.contains(x as usize) {
                        let k = choose|k: int| 0 <= k < new_free.len() && new_free[k] == x as usize;
                        assert(k > 0);
                        assert(old_free[k - 1] == x as usize);
                    }
                }
            }
        };
    }

    /// Context-free frame lemma: mutations that leave pool fields untouched preserve `pool_inv`.
    proof fn lemma_pool_inv_frame(a: VerifiedLobArena, b: VerifiedLobArena)
        requires
            a.pool_inv(),
            b.orders == a.orders,
            b.free_order_head == a.free_order_head,
            b.active_orders_count == a.active_orders_count,
            b.free_list == a.free_list,
        ensures
            b.pool_inv(),
    {
        reveal(VerifiedLobArena::pool_inv);
    }

    /// Context-free frame lemma: mutations that leave lookup fields untouched preserve `lookup_inv`.
    proof fn lemma_lookup_inv_frame(a: VerifiedLobArena, b: VerifiedLobArena)
        requires
            a.lookup_inv(),
            b.orders == a.orders,
            b.order_lookup == a.order_lookup,
            b.slot_to_table == a.slot_to_table,
        ensures
            b.lookup_inv(),
    {
        reveal(VerifiedLobArena::lookup_inv);
    }

    /// Context-free helper: updating active `slot` keeping `is_active()` and `order_id` preserves `lookup_inv`.
    proof fn lemma_lookup_inv_same_active_id(a: VerifiedLobArena, b: VerifiedLobArena, slot: usize)
        requires
            a.lookup_inv(),
            a.orders.len() == MAX_ORDERS,
            slot < MAX_ORDERS,
            a.orders[slot as int].is_active(),
            b.order_lookup == a.order_lookup,
            b.slot_to_table == a.slot_to_table,
            b.orders@ == a.orders@.update(slot as int, b.orders@[slot as int]),
            b.orders@[slot as int].is_active(),
            b.orders@[slot as int].order_id == a.orders@[slot as int].order_id,
        ensures
            b.lookup_inv(),
    {
        reveal(VerifiedLobArena::lookup_inv);
    }

    /// Context-free helper: updating active `slot` keeping `is_active()` preserves `pool_inv`.
    proof fn lemma_pool_inv_same_active(a: VerifiedLobArena, b: VerifiedLobArena, slot: usize)
        requires
            a.pool_inv(),
            slot < MAX_ORDERS,
            a.orders[slot as int].is_active(),
            b.free_order_head == a.free_order_head,
            b.active_orders_count == a.active_orders_count,
            b.free_list == a.free_list,
            b.orders@ == a.orders@.update(slot as int, b.orders@[slot as int]),
            b.orders@[slot as int].is_active(),
        ensures
            b.pool_inv(),
    {
        reveal(VerifiedLobArena::pool_inv);
        lemma_count_active_update(a.orders@, slot as int, b.orders@[slot as int], MAX_ORDERS as nat);
        assert(!a.free_list@.contains(slot));
    }

    /// Context-free helper: clearing tombstoned `slot` to inactive restores `lookup_inv`.
    proof fn lemma_lookup_inv_after_clear(
        pre_tomb: VerifiedLobArena,
        post_tomb: VerifiedLobArena,
        post_clear: VerifiedLobArena,
        slot: usize,
    )
        requires
            pre_tomb.lookup_inv(),
            pre_tomb.orders.len() == MAX_ORDERS,
            slot < MAX_ORDERS,
            post_tomb.orders == pre_tomb.orders,
            post_tomb.order_lookup.len() == MAX_ORDERS,
            post_tomb.slot_to_table@ == pre_tomb.slot_to_table@.remove(slot),
            forall|t: int| 0 <= t < MAX_ORDERS ==> {
                let entry = #[trigger] post_tomb.order_lookup[t];
                entry == SLOT_EMPTY || entry == SLOT_TOMBSTONE || (
                    (entry as usize) < MAX_ORDERS
                    && (entry as usize) != slot
                    && post_tomb.orders[entry as int].is_active()
                    && post_tomb.slot_to_table@.dom().contains(entry as usize)
                    && post_tomb.slot_to_table@[entry as usize] == t as usize
                )
            },
            forall|s: usize| #[trigger] post_tomb.slot_to_table@.dom().contains(s) ==> {
                let t = post_tomb.slot_to_table@[s];
                let h = spec_hash_order_id(post_tomb.orders[s as int].order_id);
                &&& s < MAX_ORDERS
                &&& s != slot
                &&& t < MAX_ORDERS
                &&& post_tomb.orders[s as int].is_active()
                &&& post_tomb.order_lookup[t as int] == s as u16
                &&& spec_probe_chain_ok(post_tomb.order_lookup@, h, t)
            },
            post_clear.order_lookup == post_tomb.order_lookup,
            post_clear.slot_to_table == post_tomb.slot_to_table,
            post_clear.orders@ == post_tomb.orders@.update(slot as int, post_clear.orders@[slot as int]),
            !post_clear.orders@[slot as int].is_active(),
        ensures
            post_clear.lookup_inv(),
    {
        reveal(VerifiedLobArena::lookup_inv);
    }

    /// Context-free helper: activating free `slot` with fresh `order_id` prepares `insert_order_slot`.
    proof fn lemma_prepare_insert(
        old_self: VerifiedLobArena,
        post_pop: VerifiedLobArena,
        slot: usize,
        order_id: u64,
    )
        requires
            old_self.lookup_inv(),
            old_self.orders.len() == MAX_ORDERS,
            slot < MAX_ORDERS,
            !old_self.orders[slot as int].is_active(),
            forall|s: int| 0 <= s < MAX_ORDERS && old_self.orders[s].is_active()
                ==> old_self.orders[s].order_id != order_id,
            post_pop.order_lookup == old_self.order_lookup,
            post_pop.slot_to_table == old_self.slot_to_table,
            post_pop.orders@ == old_self.orders@.update(slot as int, post_pop.orders@[slot as int]),
            post_pop.orders@[slot as int].is_active(),
            post_pop.orders@[slot as int].order_id == order_id,
        ensures
            post_pop.order_lookup.len() == MAX_ORDERS,
            !post_pop.slot_to_table@.dom().contains(slot),
            forall|t: int| 0 <= t < MAX_ORDERS ==> {
                let entry = #[trigger] post_pop.order_lookup[t];
                entry == SLOT_EMPTY || entry == SLOT_TOMBSTONE || (
                    (entry as usize) < MAX_ORDERS
                    && (entry as usize) != slot
                    && post_pop.orders[entry as int].is_active()
                    && post_pop.slot_to_table@.dom().contains(entry as usize)
                    && post_pop.slot_to_table@[entry as usize] == t as usize
                )
            },
            forall|s: usize| s < MAX_ORDERS && s != slot ==> (
                #[trigger] post_pop.orders[s as int].is_active() <==> post_pop.slot_to_table@.dom().contains(s)
            ),
            forall|s: usize| #[trigger] post_pop.slot_to_table@.dom().contains(s) ==> {
                let t = post_pop.slot_to_table@[s];
                let h = spec_hash_order_id(post_pop.orders[s as int].order_id);
                &&& s < MAX_ORDERS
                &&& s != slot
                &&& t < MAX_ORDERS
                &&& post_pop.orders[s as int].is_active()
                &&& post_pop.order_lookup[t as int] == s as u16
                &&& spec_probe_chain_ok(post_pop.order_lookup@, h, t)
            },
            forall|s1: int, s2: int|
                0 <= s1 < MAX_ORDERS && 0 <= s2 < MAX_ORDERS && s1 != s2
                    && post_pop.orders[s1].is_active() && post_pop.orders[s2].is_active()
                ==> post_pop.orders[s1].order_id != post_pop.orders[s2].order_id,
    {
        reveal(VerifiedLobArena::lookup_inv);
    }

    /// Context-free helper: popping `slot = old_self.free_list@[0]` preserves `pool_inv`.
    proof fn lemma_pool_inv_pop(old_self: VerifiedLobArena, post_pop: VerifiedLobArena, slot: usize)
        requires
            old_self.pool_inv(),
            slot < MAX_ORDERS,
            old_self.free_order_head != SLOT_EMPTY,
            old_self.free_order_head as usize == slot,
            old_self.active_orders_count < MAX_ORDERS as u16,
            post_pop.orders@ == old_self.orders@.update(slot as int, post_pop.orders@[slot as int]),
            post_pop.orders@[slot as int].is_active(),
            post_pop.free_order_head == old_self.orders@[slot as int].next_idx,
            post_pop.active_orders_count == old_self.active_orders_count + 1,
            post_pop.free_list@ == old_self.free_list@.subrange(1, old_self.free_list@.len() as int),
        ensures
            !old_self.orders@[slot as int].is_active(),
            post_pop.pool_inv(),
            (post_pop.active_orders_count as nat) == spec_count_active(post_pop.orders@, MAX_ORDERS as nat),
    {
        reveal(VerifiedLobArena::pool_inv);
        Self::lemma_pool_after_pop(
            old_self.orders@,
            post_pop.orders@,
            old_self.free_list@,
            post_pop.free_list@,
            slot,
            old_self.active_orders_count,
            post_pop.active_orders_count,
            post_pop.free_order_head,
        );
    }

    /// Context-free helper: pushing active `slot` onto free_list preserves `pool_inv`.
    proof fn lemma_pool_inv_push(old_self: VerifiedLobArena, post_push: VerifiedLobArena, slot: usize)
        requires
            old_self.pool_inv(),
            slot < MAX_ORDERS,
            old_self.orders@[slot as int].is_active(),
            old_self.active_orders_count > 0,
            post_push.orders@ == old_self.orders@.update(slot as int, post_push.orders@[slot as int]),
            !post_push.orders@[slot as int].is_active(),
            post_push.orders@[slot as int].next_idx == old_self.free_order_head,
            post_push.free_order_head == slot as u16,
            post_push.active_orders_count == old_self.active_orders_count - 1,
            post_push.free_list@ == seq![slot] + old_self.free_list@,
        ensures
            post_push.pool_inv(),
    {
        reveal(VerifiedLobArena::pool_inv);
        Self::lemma_pool_after_push(
            old_self.orders@,
            post_push.orders@,
            old_self.free_list@,
            post_push.free_list@,
            slot,
            old_self.active_orders_count,
            post_push.active_orders_count,
            old_self.free_order_head,
        );
    }

    /// Context-free helper: an active slot implies `active_orders_count > 0`.
    proof fn lemma_active_implies_count_pos(a: VerifiedLobArena, slot: usize)
        requires
            a.pool_inv(),
            slot < MAX_ORDERS,
            a.orders@[slot as int].is_active(),
        ensures
            a.active_orders_count > 0,
    {
        reveal(VerifiedLobArena::pool_inv);
        assert(!a.free_list@.contains(slot));
        if a.active_orders_count == 0 {
            assert(a.free_list@.len() == MAX_ORDERS);
            // Map 0..4096 injectively into {0..4096} \ {slot}
            let dom_set: Set<int> = vstd::set_lib::set_int_range(0, MAX_ORDERS as int);
            let codom_set: Set<int> = dom_set.remove(slot as int);
            vstd::set_lib::lemma_int_range(0, MAX_ORDERS as int);
            let f = |k: int| a.free_list@[k] as int;
            let img: Set<int> = dom_set.map(f);
            assert forall|x: int, y: int| dom_set.contains(x) && dom_set.contains(y) && f(x) == f(y)
                implies x == y by {
                if x < y {
                    assert(a.free_list@[x] != a.free_list@[y]);
                } else if y < x {
                    assert(a.free_list@[y] != a.free_list@[x]);
                }
            };
            vstd::set_lib::lemma_map_size(dom_set, img, f);
            assert(img.subset_of(codom_set)) by {
                assert forall|y: int| img.contains(y) implies codom_set.contains(y) by {
                    let k = choose|k: int| dom_set.contains(k) && f(k) == y;
                    assert(a.free_list@[k] < MAX_ORDERS && a.free_list@[k] != slot);
                };
            };
            vstd::set_lib::lemma_len_subset(img, codom_set);
            assert(false);
        }
    }

    fn process_add(&mut self, order_id: u64, side: u8, price: u32, volume: u32)
        requires
            old(self).inv(),
        ensures
            final(self).inv(),
    {
        if self.find_order_slot(order_id).is_some() {
            return;
        }
        if self.free_order_head != SLOT_EMPTY
            && (self.free_order_head as usize) < MAX_ORDERS
            && self.active_orders_count < MAX_ORDERS as u16
        {
            let slot = self.free_order_head as usize;
            let next_free = self.orders[slot].next_idx;
            let ghost old_self = *self;
            let ghost old_free = self.free_list@;
            let old_active = self.active_orders_count;

            proof {
                reveal(VerifiedLobArena::pool_inv);
                assert(old_free.len() > 0 && old_free[0] == slot);
            }

            self.free_order_head = next_free;
            let new_entry = OrderSlot {
                order_id,
                price,
                volume,
                side,
                flags: FLAG_ACTIVE,
                next_idx: SLOT_EMPTY,
            };
            self.orders.set(slot, new_entry);
            self.active_orders_count = old_active + 1;
            let ghost new_free = old_free.subrange(1, old_free.len() as int);
            self.free_list = Ghost(new_free);

            let ghost post_pop = *self;
            proof {
                lemma_flags_active_value(new_entry);
                Self::lemma_pool_inv_pop(old_self, post_pop, slot);
                Self::lemma_prepare_insert(old_self, post_pop, slot, order_id);
                self.lemma_exists_free_lookup_slot(slot);
            }

            self.insert_order_slot(order_id, slot);
            let ghost post_insert = *self;
            proof {
                Self::lemma_pool_inv_frame(post_pop, post_insert);
            }
            self.add_depth(side, price, volume);
            proof {
                Self::lemma_pool_inv_frame(post_insert, *self);
                Self::lemma_lookup_inv_frame(post_insert, *self);
            }
        }
    }

    fn process_cancel(&mut self, order_id: u64)
        requires
            old(self).inv(),
        ensures
            final(self).inv(),
    {
        if let Some(slot) = self.find_order_slot(order_id) {
            let p = self.orders[slot].price;
            let v = self.orders[slot].volume;
            let s = self.orders[slot].side;

            let ghost pre_rm = *self;
            self.remove_depth(s, p, v, true);
            let ghost pre_tomb = *self;
            proof {
                Self::lemma_pool_inv_frame(pre_rm, pre_tomb);
                Self::lemma_lookup_inv_frame(pre_rm, pre_tomb);
            }

            self.remove_order_slot_tombstone(order_id, slot);
            let ghost post_tomb = *self;
            let ghost old_free = self.free_list@;
            let old_head = self.free_order_head;
            let old_active = self.active_orders_count;
            proof {
                Self::lemma_active_implies_count_pos(pre_tomb, slot);
            }
            let cleared = OrderSlot {
                order_id: self.orders[slot].order_id,
                price: p,
                volume: v,
                side: s,
                flags: 0,
                next_idx: old_head,
            };
            self.orders.set(slot, cleared);
            self.free_order_head = slot as u16;
            self.active_orders_count = old_active - 1;
            let ghost new_free = seq![slot] + old_free;
            self.free_list = Ghost(new_free);
            proof {
                lemma_flags_active_value(cleared);
                Self::lemma_pool_inv_push(pre_tomb, *self, slot);
                Self::lemma_lookup_inv_after_clear(pre_tomb, post_tomb, *self, slot);
            }
        }
    }

    fn process_replace(&mut self, order_id: u64, side: u8, price: u32, volume: u32)
        requires
            old(self).inv(),
        ensures
            final(self).inv(),
    {
        if let Some(slot) = self.find_order_slot(order_id) {
            let old_price = self.orders[slot].price;
            let old_volume = self.orders[slot].volume;
            let old_side = self.orders[slot].side;

            let ghost pre_rm = *self;
            self.remove_depth(old_side, old_price, old_volume, true);
            let ghost pre_upd = *self;
            proof {
                Self::lemma_pool_inv_frame(pre_rm, pre_upd);
                Self::lemma_lookup_inv_frame(pre_rm, pre_upd);
            }

            let updated = OrderSlot {
                order_id,
                price,
                volume,
                side,
                flags: FLAG_ACTIVE,
                next_idx: self.orders[slot].next_idx,
            };
            self.orders.set(slot, updated);
            let ghost post_upd = *self;
            proof {
                lemma_flags_active_value(updated);
                Self::lemma_pool_inv_same_active(pre_upd, post_upd, slot);
                Self::lemma_lookup_inv_same_active_id(pre_upd, post_upd, slot);
            }
            self.add_depth(side, price, volume);
            proof {
                Self::lemma_pool_inv_frame(post_upd, *self);
                Self::lemma_lookup_inv_frame(post_upd, *self);
            }
        }
    }

    fn process_execute(&mut self, order_id: u64, volume: u32)
        requires
            old(self).inv(),
        ensures
            final(self).inv(),
    {
        if let Some(slot) = self.find_order_slot(order_id) {
            let cur_vol = self.orders[slot].volume;
            let exec_vol = if cur_vol < volume { cur_vol } else { volume };
            let s = self.orders[slot].side;
            let p = self.orders[slot].price;
            let rem_vol = cur_vol - exec_vol;
            let is_fully_executed = rem_vol == 0;

            let ghost pre_upd = *self;
            let mut entry = self.orders[slot];
            entry.volume = rem_vol;
            self.orders.set(slot, entry);
            let ghost post_upd = *self;
            proof {
                lemma_flags_active_value(pre_upd.orders@[slot as int]);
                lemma_flags_active_value(entry);
                Self::lemma_pool_inv_same_active(pre_upd, post_upd, slot);
                Self::lemma_lookup_inv_same_active_id(pre_upd, post_upd, slot);
            }

            self.remove_depth(s, p, exec_vol, is_fully_executed);
            let ghost pre_tomb = *self;
            proof {
                Self::lemma_pool_inv_frame(post_upd, pre_tomb);
                Self::lemma_lookup_inv_frame(post_upd, pre_tomb);
            }

            if is_fully_executed {
                self.remove_order_slot_tombstone(order_id, slot);
                let ghost post_tomb = *self;
                let ghost old_free = self.free_list@;
                let old_head = self.free_order_head;
                let old_active = self.active_orders_count;
                proof {
                    Self::lemma_active_implies_count_pos(pre_tomb, slot);
                }
                let cleared = OrderSlot {
                    order_id,
                    price: p,
                    volume: 0,
                    side: s,
                    flags: 0,
                    next_idx: old_head,
                };
                self.orders.set(slot, cleared);
                self.free_order_head = slot as u16;
                self.active_orders_count = old_active - 1;
                let ghost new_free = seq![slot] + old_free;
                self.free_list = Ghost(new_free);
                proof {
                    lemma_flags_active_value(cleared);
                    Self::lemma_pool_inv_push(pre_tomb, *self, slot);
                    Self::lemma_lookup_inv_after_clear(pre_tomb, post_tomb, *self, slot);
                }
            }
        }
    }

    /// Processes one Level-3 tick (`ACTION_ADD`, `ACTION_CANCEL`, `ACTION_REPLACE`, `ACTION_EXECUTE`).
    /// Proves panic-freedom and full invariant preservation (`inv()`) across every valid or invalid input!
    pub fn process_tick(
        &mut self,
        action: u8,
        order_id: u64,
        side: u8,
        price: u32,
        volume: u32,
    ) -> (rc: i32)
        requires
            old(self).inv(),
        ensures
            final(self).inv(),
            rc == 0 || rc == -1,
            (final(self).active_orders_count as nat) + final(self).free_list@.len() == MAX_ORDERS,
    {
        let rc = if side > SIDE_ASK {
            -1
        } else if action == ACTION_ADD {
            self.process_add(order_id, side, price, volume);
            0
        } else if action == ACTION_CANCEL {
            self.process_cancel(order_id);
            0
        } else if action == ACTION_REPLACE {
            self.process_replace(order_id, side, price, volume);
            0
        } else if action == ACTION_EXECUTE {
            self.process_execute(order_id, volume);
            0
        } else {
            -1
        };
        proof {
            reveal(VerifiedLobArena::pool_inv);
        }
        rc
    }

    /// Unbounded sequence verification: arbitrary `(ADD, CANCEL, REPLACE, EXECUTE)` tick streams
    /// never panic and preserve partition conservation, price-level sortedness, and tombstone soundness.
    pub fn process_tick_sequence(
        &mut self,
        actions: &[u8],
        order_ids: &[u64],
        sides: &[u8],
        prices: &[u32],
        volumes: &[u32],
    ) -> (rc: i32)
        requires
            old(self).inv(),
            order_ids.len() == actions.len(),
            sides.len() == actions.len(),
            prices.len() == actions.len(),
            volumes.len() == actions.len(),
        ensures
            final(self).inv(),
            (final(self).active_orders_count as nat) + final(self).free_list@.len() == MAX_ORDERS,
            rc == 0 || rc == -1,
    {
        let mut i: usize = 0;
        while i < actions.len()
            invariant
                0 <= i <= actions.len(),
                self.inv(),
                order_ids.len() == actions.len(),
                sides.len() == actions.len(),
                prices.len() == actions.len(),
                volumes.len() == actions.len(),
            decreases actions.len() - i,
        {
            let rc = self.process_tick(actions[i], order_ids[i], sides[i], prices[i], volumes[i]);
            if rc != 0 {
                return rc;
            }
            i = i + 1;
        }
        proof {
            reveal(VerifiedLobArena::pool_inv);
        }
        0
    }

    /// Verified top-of-book accessors.
    pub fn best_bid(&self) -> (res: (u32, u32))
        requires
            self.inv(),
        ensures
            self.num_bid_levels > 0 ==> res == (self.bid_prices[0], self.bid_volumes[0]),
            self.num_bid_levels == 0 ==> res == (0u32, 0u32),
    {
        if self.num_bid_levels > 0 {
            (self.bid_prices[0], self.bid_volumes[0])
        } else {
            (0, 0)
        }
    }

    pub fn best_ask(&self) -> (res: (u32, u32))
        requires
            self.inv(),
        ensures
            self.num_ask_levels > 0 ==> res == (self.ask_prices[0], self.ask_volumes[0]),
            self.num_ask_levels == 0 ==> res == (0u32, 0u32),
    {
        if self.num_ask_levels > 0 {
            (self.ask_prices[0], self.ask_volumes[0])
        } else {
            (0, 0)
        }
    }
}

} // verus!
