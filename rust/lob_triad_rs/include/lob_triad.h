/**
 * @file lob_triad.h
 * @brief ANSI C99/C11/C++17 Header for sneed-and-feed/lob-triad.
 *
 * Exposes the 64-byte aligned static LOBStateArena (254,720 B <= 1.5 MB L2 SRAM,
 * ABI-identical across 32-bit and 64-bit targets), Level-3 order book event engine,
 * TemporalClockContentSplitter (H_clock + H_nope), 3-point discrete Morse impulse gate,
 * and so(C) skew-symmetric Cayley rotor tie-breaker with zero heap allocations.
 *
 * License: CC0-1.0 (Public Domain)
 */

#ifndef LOB_TRIAD_H
#define LOB_TRIAD_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* 64-byte cache-line alignment macros for C11, C++11, MSVC, GCC, and Clang */
#if defined(__cplusplus) && (__cplusplus >= 201103L)
  #define LOB_ALIGN64 alignas(64)
  #define LOB_STRUCT_ALIGN64 alignas(64)
  #define LOB_MEMBER_ALIGN64
#elif defined(_MSC_VER)
  #define LOB_ALIGN64 __declspec(align(64))
  #define LOB_STRUCT_ALIGN64 __declspec(align(64))
  #define LOB_MEMBER_ALIGN64
#elif defined(__STDC_VERSION__) && (__STDC_VERSION__ >= 201112L)
  #define LOB_ALIGN64 _Alignas(64)
  #if defined(__GNUC__) || defined(__clang__)
    #define LOB_STRUCT_ALIGN64 __attribute__((aligned(64)))
    #define LOB_MEMBER_ALIGN64
  #else
    #define LOB_STRUCT_ALIGN64
    #define LOB_MEMBER_ALIGN64 _Alignas(64)
  #endif
#elif defined(__GNUC__) || defined(__clang__)
  #define LOB_ALIGN64 __attribute__((aligned(64)))
  #define LOB_STRUCT_ALIGN64 __attribute__((aligned(64)))
  #define LOB_MEMBER_ALIGN64
#else
  #define LOB_ALIGN64
  #define LOB_STRUCT_ALIGN64
  #define LOB_MEMBER_ALIGN64
#endif

/* Compile-time static assertion helper for C11, C++11, and C99 fallback */
#if defined(__cplusplus) && (__cplusplus >= 201103L)
  #define LOB_STATIC_ASSERT(cond, msg) static_assert(cond, msg)
#elif defined(__STDC_VERSION__) && (__STDC_VERSION__ >= 201112L)
  #define LOB_STATIC_ASSERT(cond, msg) _Static_assert(cond, msg)
#else
  #define LOB_STATIC_ASSERT_JOIN2(a, b) a##b
  #define LOB_STATIC_ASSERT_JOIN(a, b) LOB_STATIC_ASSERT_JOIN2(a, b)
  #define LOB_STATIC_ASSERT(cond, msg) \
      typedef char LOB_STATIC_ASSERT_JOIN(lob_static_assert_line_, __LINE__)[(cond) ? 1 : -1]
#endif

/* Arena Capacities & Constants */
#define LOB_MAX_LEVELS_PER_SIDE 256
#define LOB_MAX_ORDERS 4096
#define LOB_HISTORY_CAPACITY 64
#define LOB_MAX_CHANNELS 8
#define LOB_SCRATCH_SIZE 65536
#define LOB_ARENA_SIZE_BYTES 254720
#define LOB_ARENA_MAX_CEILING_BYTES 1572864

/* Order Book Side Codes */
#define LOB_SIDE_BID 0
#define LOB_SIDE_ASK 1

/* Level-3 Event Action Codes */
#define LOB_ACTION_ADD 1
#define LOB_ACTION_CANCEL 2
#define LOB_ACTION_REPLACE 3
#define LOB_ACTION_EXECUTE 4

/* Discrete Morse Gate Classification Codes */
#define LOB_CLASSIFICATION_NOMINAL 0
#define LOB_CLASSIFICATION_PENDING_IMPULSE 1
#define LOB_CLASSIFICATION_STEP_MANEUVER 2
#define LOB_CLASSIFICATION_GLINT_REJECTED 3

/* Order Entry Flags */
#define LOB_FLAG_ACTIVE 0x01
#define LOB_FLAG_CAUSAL 0x02
#define LOB_FLAG_FLICKER 0x04

/** Level-3 Order Entry (40 bytes, 8-byte aligned). */
typedef struct OrderEntry {
    uint64_t order_id;
    uint32_t price;
    uint32_t volume;
    uint8_t side;
    uint8_t flags;
    uint16_t pad0;
    uint64_t timestamp_ns;
    uint16_t level_idx;
    uint16_t next_idx;
    uint16_t prev_idx;
    uint16_t pad1;
} OrderEntry;

/** Depth Snapshot for Quote Flicker & Continuity Analysis (136 bytes, 8-byte aligned). */
typedef struct DepthSnapshot {
    uint64_t timestamp_ns;
    uint32_t best_bid_price;
    uint32_t best_bid_volume;
    uint32_t best_ask_price;
    uint32_t best_ask_volume;
    float mid_price;
    float micro_price;
    float raw_ofi;
    float purified_ofi;
    uint8_t last_event_action;
    uint8_t last_event_side;
    uint8_t pad[2];
    uint32_t last_event_price;
    uint32_t last_event_volume;
    uint8_t pad_tail[80];
} DepthSnapshot;

/** 3-Point Discrete Morse Impulse Gate State (64 bytes, 8-byte aligned). */
typedef struct MorseGateState {
    int32_t gate_status;
    float v_prev2;
    float v_prev1;
    float v_curr;
    float pending_v;
    uint64_t pending_dt_ns;
    float pending_nis;
    float variance;
    float chi2_threshold;
    uint64_t tau_ref_ns;
    uint32_t total_glints;
    uint32_t total_steps;
} MorseGateState;

/**
 * Static cache-resident LOBStateArena (254,720 B <= 1.5 MB L2 SRAM, 0 heap allocations).
 * 64-byte aligned with architecture-invariant fixed-width fields across 32-bit & 64-bit targets.
 */
typedef struct LOB_STRUCT_ALIGN64 LOBStateArena {
    LOB_MEMBER_ALIGN64 uint32_t bid_prices[LOB_MAX_LEVELS_PER_SIDE];
    uint32_t bid_volumes[LOB_MAX_LEVELS_PER_SIDE];
    uint16_t bid_order_counts[LOB_MAX_LEVELS_PER_SIDE];
    uint64_t num_bid_levels;

    uint32_t ask_prices[LOB_MAX_LEVELS_PER_SIDE];
    uint32_t ask_volumes[LOB_MAX_LEVELS_PER_SIDE];
    uint16_t ask_order_counts[LOB_MAX_LEVELS_PER_SIDE];
    uint64_t num_ask_levels;

    OrderEntry orders[LOB_MAX_ORDERS];
    uint16_t order_lookup[LOB_MAX_ORDERS];
    uint16_t free_order_head;
    uint16_t active_orders_count;

    DepthSnapshot history[LOB_HISTORY_CAPACITY];
    uint64_t history_head;
    uint64_t history_len;

    uint8_t clock_mask[LOB_MAX_LEVELS_PER_SIDE * 2];
    uint8_t nope_mask[LOB_MAX_LEVELS_PER_SIDE * 2];

    double cum_raw_ofi;
    double cum_purified_ofi;
    uint64_t total_trades_volume;
    uint64_t total_spoof_volume;
    uint64_t trades_count;
    uint64_t spoof_cancels_count;

    MorseGateState morse;

    float triad_tensor[LOB_MAX_CHANNELS * LOB_MAX_CHANNELS * LOB_MAX_CHANNELS];
    float venue_state[LOB_MAX_CHANNELS];
    float market_regime[LOB_MAX_CHANNELS];
    uint64_t num_venues;
    float last_spherical_drift;

    uint64_t ticks_processed;
    uint64_t last_tick_timestamp_ns;

    uint8_t scratch_buffer[LOB_SCRATCH_SIZE];
} LOBStateArena;

LOB_STATIC_ASSERT(sizeof(OrderEntry) == 40, "OrderEntry size must be 40 bytes");
LOB_STATIC_ASSERT(sizeof(DepthSnapshot) == 136, "DepthSnapshot size must be 136 bytes");
LOB_STATIC_ASSERT(sizeof(MorseGateState) == 64, "MorseGateState size must be 64 bytes");
LOB_STATIC_ASSERT(sizeof(LOBStateArena) == LOB_ARENA_SIZE_BYTES, "LOBStateArena size must be 254720 bytes");

/* ========================================================================= */
/* Arena Lifecycle & Level-3 Order Book Operators                            */
/* ========================================================================= */

/**
 * @brief Returns sizeof(LOBStateArena) in bytes (254,720).
 */
size_t lob_arena_size_bytes(void);

/**
 * @brief Zero-initializes a 64-byte aligned LOBStateArena in-place.
 * @param arena_ptr Pointer to a 64-byte aligned LOBStateArena allocation.
 * @return 0 on success, -1 if @p arena_ptr is NULL or not 64-byte aligned.
 */
int32_t lob_arena_init(LOBStateArena *arena_ptr);

/**
 * @brief Resets a 64-byte aligned LOBStateArena in-place without stack spill.
 * @param arena_ptr Pointer to a 64-byte aligned LOBStateArena allocation.
 * @return 0 on success, -1 if @p arena_ptr is NULL or not 64-byte aligned.
 */
int32_t lob_arena_reset(LOBStateArena *arena_ptr);

/**
 * @brief Processes a single Level-3 market event tick (ADD, CANCEL, REPLACE, EXECUTE).
 * @param arena_ptr Pointer to a 64-byte aligned LOBStateArena.
 * @param action Event action code (LOB_ACTION_*).
 * @param order_id Unique 64-bit order identifier.
 * @param side Side code (LOB_SIDE_BID or LOB_SIDE_ASK).
 * @param price Discrete integer price tick.
 * @param volume Order share/contract quantity.
 * @param timestamp_ns Event timestamp in nanoseconds.
 * @return 0 on success, -1 on invalid pointer/alignment, action, or side.
 */
int32_t lob_arena_process_tick(
    LOBStateArena *arena_ptr,
    uint8_t action,
    uint64_t order_id,
    uint8_t side,
    uint32_t price,
    uint32_t volume,
    uint64_t timestamp_ns
);

/**
 * @brief Reads current top-of-book best bid and best ask prices and volumes.
 * @param arena_ptr Pointer to a 64-byte aligned LOBStateArena.
 * @param best_bid_p Optional output pointer for best bid price (may be NULL).
 * @param best_bid_v Optional output pointer for best bid volume (may be NULL).
 * @param best_ask_p Optional output pointer for best ask price (may be NULL).
 * @param best_ask_v Optional output pointer for best ask volume (may be NULL).
 * @return 0 on success, -1 if @p arena_ptr is NULL or misaligned.
 */
int32_t lob_arena_get_top_of_book(
    const LOBStateArena *arena_ptr,
    uint32_t *best_bid_p,
    uint32_t *best_bid_v,
    uint32_t *best_ask_p,
    uint32_t *best_ask_v
);

/**
 * @brief Returns the Cont-Stoikov volume-weighted micro-price (0.0f if @p arena_ptr is invalid).
 */
float lob_arena_get_micro_price(const LOBStateArena *arena_ptr);

/**
 * @brief Returns the top-of-book mid-price (0.0f if @p arena_ptr is invalid).
 */
float lob_arena_get_mid_price(const LOBStateArena *arena_ptr);

/**
 * @brief Reads cumulative raw and quote-flicker-purified Order Flow Imbalance (OFI).
 * @param arena_ptr Pointer to a 64-byte aligned LOBStateArena.
 * @param raw_ofi Optional output pointer receiving cumulative raw OFI (may be NULL).
 * @param purified_ofi Optional output pointer receiving cumulative purified OFI (may be NULL).
 * @return 0 on success, -1 if @p arena_ptr is NULL or misaligned.
 */
int32_t lob_arena_get_ofi(
    const LOBStateArena *arena_ptr,
    double *raw_ofi,
    double *purified_ofi
);

/**
 * @brief Steps the 3-point discrete Morse impulse gate with 1-sample causal deferral.
 * @param arena_ptr Pointer to a 64-byte aligned LOBStateArena.
 * @param mid_price Finite mid-price or micro-price observation.
 * @param delta_t_ns Inter-arrival interval in nanoseconds.
 * @return LOB_CLASSIFICATION_* code on success, -1 on invalid pointer/alignment or non-finite price.
 */
int32_t lob_arena_step_morse_gate(
    LOBStateArena *arena_ptr,
    float mid_price,
    uint64_t delta_t_ns
);

/**
 * @brief Evaluates the so(C) skew-symmetric triad tie-breaker and SO(C) Cayley rotor update.
 * @param arena_ptr Pointer to a 64-byte aligned LOBStateArena.
 * @param eta Finite rotor step gain.
 * @param drift_out Optional output pointer receiving | ||v_new||^2 - ||v_old||^2 | (may be NULL).
 * @return 0 on success, -1 on invalid pointer/alignment or non-finite @p eta.
 */
int32_t lob_arena_evaluate_triad(
    LOBStateArena *arena_ptr,
    float eta,
    float *drift_out
);

/**
 * @brief Evaluates Peter Acklam's inverse standard normal CDF Phi^{-1}(p) in float32
 *        (clamped to [0.0001, 0.9999], evaluated in f64 for < 1e-6 accuracy).
 */
float lob_inv_normal_cdf_f32(float p);

/**
 * @brief Processes a columnar batch of @p count Level-3 market event ticks in one FFI call.
 * @return 0 on success, -1 on invalid pointer/alignment/overlap or invalid tick action/side.
 */
int32_t lob_arena_process_ticks_batch(
    LOBStateArena *arena_ptr,
    const uint8_t *actions,
    const uint64_t *order_ids,
    const uint8_t *sides,
    const uint32_t *prices,
    const uint32_t *volumes,
    const uint64_t *timestamps_ns,
    size_t count
);

/**
 * @brief Configures discrete Morse gate parameters (pass 0.0f / 0 to leave a field unchanged).
 * @return 0 on success, -1 on invalid pointer/alignment or negative/non-finite parameters.
 */
int32_t lob_arena_set_morse_params(
    LOBStateArena *arena_ptr,
    float variance,
    float chi2_threshold,
    uint64_t tau_ref_ns
);

/**
 * @brief Configures so(C) triad tie-breaker tensor (512 floats), venue_state (8 floats),
 *        market_regime (8 floats), and num_venues (2..=8, or 0 to leave unchanged).
 *        Any pointer argument may be NULL to keep existing arena data unchanged.
 * @return 0 on success, -1 on invalid pointer/alignment/overlap, out-of-range num_venues, or non-finite values.
 */
int32_t lob_arena_set_triad_params(
    LOBStateArena *arena_ptr,
    const float *triad_tensor,
    const float *venue_state,
    const float *market_regime,
    uint64_t num_venues
);

/**
 * @brief Reads current venue_state (8 floats) and num_venues from LOBStateArena.
 */
int32_t lob_arena_get_triad_state(
    const LOBStateArena *arena_ptr,
    float *venue_state_out,
    uint64_t *num_venues_out
);

/**
 * @brief Returns active order count at price level (side, price), 0 if absent, or -1 on invalid input.
 */
int32_t lob_arena_get_level_order_count(
    const LOBStateArena *arena_ptr,
    uint8_t side,
    uint32_t price
);

/**
 * @brief Reads core arena telemetry counters (any output pointer may be NULL).
 */
int32_t lob_arena_get_telemetry(
    const LOBStateArena *arena_ptr,
    uint64_t *ticks_processed,
    uint64_t *trades_count,
    uint64_t *total_trades_volume,
    uint64_t *spoof_cancels_count,
    uint64_t *total_spoof_volume,
    uint16_t *active_orders_count
);

#ifdef __cplusplus
}
#endif

#endif /* LOB_TRIAD_H */
