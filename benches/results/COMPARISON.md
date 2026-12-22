# Fluid-rs vs Fluid C# — Apples-to-Apples Benchmark Comparison

Date: 2026-12-22
Machine: Linux ARM64 (aarch64) — Omarchy
CPU: ARM64 (same architecture for both)
.NET: 10.0.16 (Arm64 RyuJIT AdvSIMD)
Rust: 1.100.1 (zero `unsafe` in `Fluid-rs/src/` library)
BenchmarkDotNet: v0.14.0 (ShortRun: 3 iterations, 3 warmups)
criterion.rs: 0.5 (50 samples, 500ms warmup, 2–3s measurement)

Both benchmarks use the SAME templates (`product.liquid`, `blogpost.liquid` from `Fluid.Benchmarks`)
and the SAME data model (100 products with name, price, description).

---

## HEAD-TO-HEAD: Same Machine, Same Templates

| Benchmark | Fluid C# (.NET 10) | Fluid-rs (final) | Winner | Speedup |
|---|---:|---:|---|---:|
| **Parse** (`product.liquid`) | 3.025 µs | **1.15 µs** | **Fluid-rs** | **2.63x faster** |
| **ParseBig** (`blogpost.liquid`) | 9.151 µs | **5.30 µs** | **Fluid-rs** | **1.73x faster** |
| **Render** (100 products) | 22.870 µs | **13.98 µs** | **Fluid-rs** | **1.64x faster** |
| **ParseAndRender** (100 products) | 28.338 µs | **15.30 µs** | **Fluid-rs** | **1.85x faster** |

**Fluid-rs beats Fluid C# (.NET 10) on all 4 head-to-head benchmarks.**

### Memory Allocated (per operation, heap only)

| Benchmark | Fluid C# (.NET 10) | Fluid-rs (final) | Ratio |
|---|---:|---:|---:|
| Parse | **2.54 KB** | 6.07 KB (30 allocs) | 2.39x more |
| ParseBig | 7.35 KB | not measured | — |
| **Render** | 36.31 KB | **16.01 KB (2 allocs)** | **2.27x less** |
| **ParseAndRender** | 39.53 KB | **22.08 KB (32 allocs)** | **1.79x less** |

Fluid-rs render: **2 allocations** per operation (down from 1,228 at baseline and 410 after Phase 2) — just the 16 KB output `String` buffer plus one small context allocation; zero per-item or per-filter heap allocations during the 100-product render loop.
Peak memory during render: **16.01 KB** (down from 145 KB).

### Total Process Memory (RSS — Resident Set Size)

Measured via `/proc/self/status` (`VmRSS` / `VmHWM`) — includes binary, stack, runtime, and all heap.

| Metric | Fluid C# (.NET 10) | Fluid-rs | Ratio |
|---|---:|---:|---:|
| **Baseline RSS** (process start) | ~50,000 KB (CLR runtime) | **3,536 KB** | **14.1x less** |
| **RSS after Parse x1000** | 57,236 KB | **6,652 KB** | **8.6x less** |
| **RSS after Render x1000** | 65,364 KB | **6,652 KB** | **9.8x less** |
| **RSS after ParseAndRender x1000** | 69,608 KB | **6,652 KB** | **10.5x less** |
| **Peak RSS (HWM)** | 69,608 KB | **6,652 KB** | **10.5x less** |

**Fluid-rs uses ~10.5x less total process memory than Fluid C# (.NET 10).**

The .NET runtime (CLR, JIT, GC) alone consumes ~50 MB of RSS before any template is parsed. Fluid-rs has a baseline of just ~3.5 MB. During benchmarks, .NET RSS grows by ~20 MB while Fluid-rs RSS grows by only ~3 MB.

**Raw mem_bench output:** See `mem-bench-rust.txt` and `mem-bench-dotnet.txt` in this directory.

---

## Fluid-rs: Baseline → Phase 2 → Final (Stages 1–6)

| Benchmark | Original Baseline | After Phase 2 | Final (Stages 1–6) | Total Improvement |
|---|---:|---:|---:|---:|
| **Parse** (`product.liquid`) | 1.76 µs | 1.78 µs | **1.15 µs** | **35% faster (1.53x)** |
| **ParseBig** (`blogpost.liquid`) | 9.18 µs | 9.47 µs | **5.30 µs** | **42% faster (1.73x)** |
| **Render** (100 products) | 156.82 µs | 31.59 µs | **13.98 µs** | **91% faster (11.2x)** |
| **ParseAndRender** (100 products) | 160.07 µs | 33.61 µs | **15.30 µs** | **90% faster (10.5x)** |
| **Simple Loop** (100 items) | 43.59 µs | 7.86 µs | **2.83 µs** | **94% faster (15.4x)** |
| **Nested Loop** (10×10) | 68.51 µs | 16.76 µs | **6.32 µs** | **91% faster (10.8x)** |
| **Filter Heavy** (50 items × 4 filters) | 68.59 µs | 39.93 µs | **12.85 µs** | **81% faster (5.3x)** |
| **Assign Heavy** (100 items × 5 assigns) | 109.46 µs | 33.24 µs | **12.69 µs** | **88% faster (8.6x)** |
| **Conditional** (100 items if/else) | 72.38 µs | 19.38 µs | **6.23 µs** | **91% faster (11.6x)** |
| **String Interpolation** (4 vars) | 15.45 µs | 0.56 µs | **0.34 µs** | **98% faster (44.8x)** |

All 76 tests (including full Fluid v3 reference parity and regression tests) pass with zero `unsafe` code in the library.

---

## Optimization Phases & Stages Applied

### Earlier Phases (Baseline → Phase 2)

| Phase | Changes | Render Impact |
|---|---|---:|
| Tier 1 | Inline scopes, TextSpan byte-based, output buffer, Dict fast path, member fast path, Number fast path | 156.8 → 73.2 µs |
| Phase 0 | Hoist TemplateOptions in benchmarks, 16KB buffer, i64 prices | 73.2 → 45.9 µs |
| Phase 1.1 | Truncate: borrow strings, byte-based fast path, pre-sized alloc | 45.9 → 32.5 µs |
| Phase 1.2 | Number: stack-buffer i128 formatter (no `core::fmt`, no heap) | 32.5 → 31.5 µs |
| Phase 1.3 | Zero-copy array iteration (borrow `&arc_vec[..]`) | 31.5 → 31.8 µs |
| Phase 2 | Zero-alloc lowercase check in Frame HashMap | 31.8 → 31.6 µs |

### Architecture Stages 1–6 (Phase 2 → Final)

| Stage | Changes | Key Impact |
|---|---|---|
| **Stage 1** | Safe fast `Number` formatting (`SMALL_INTS` 0..=1023 LUT + stack integer/decimal formatters) | Eliminated number formatting allocs |
| **Stage 2** | `BuiltinFilter` zero-hash enum dispatch + override bitmask, `OnceLock` default filter registry, parse-time cached literal `FilterArgs`, monomorphized `<E: Encoder>`, direct-write filter outputs (`truncate`, `strip`, `append`, `prepend`, `replace`, etc.), O(`length`) `truncate` | Render 31.6 → 21.8 µs; Filter Heavy 39.9 → 13.8 µs |
| **Stage 3** | Parse-time `is_blank` & conservative `uses_forloop` static analysis, O(1) loop-slot updates (`init_current_slot`/`set_current_slot`), copy-on-write `Arc::make_mut` for `ForLoopData`, inline `for_continue` | Simple Loop 7.9 → 2.9 µs; Render → 18.0 µs (2 allocs!) |
| **Stage 4** | Inline 4-frame stack + `INLINE_CAPACITY = 6` + boxed overflow maps, zero-clone `global_values`, `eval_bool` (no `Value::Binary` allocs), `TextSpan::prepare_str`, `replace_write_to` | Conditional 19.4 → 7.5 µs; Assign Heavy 33.2 → 14.1 µs; Render → 15.8 µs |
| **Stage 5** | 24-byte `Value` (`size_of::<Value>() == 24`), 22-byte inline SSO `StrValue` (`StrRepr`), boxed `BigNumber` & `DateZoned`, zero-alloc inline stack fast paths in `filters/string.rs` | Render → 15.4 µs; Assign Heavy → 13.2 µs; String Interp → 342 ns |
| **Stage 6** | Compact 12-byte `TextSpan` (`u32` offsets + `u8` flags) + contiguous `TextTable`, byte-slice `Parser<'a>` (`&str`/`&[u8]` with zero-alloc token slicing & `Cow` strings), hoisted `Statement::Text`/`Statement::Output` dispatch in `render_block` | Parse 1.89 → **1.15 µs**; ParseBig 9.35 → **5.30 µs**; Render → **13.98 µs**; ParseAndRender → **15.30 µs** |

---

## Fluid-rs vs `liquid` Crate 0.26.11 (Same Machine)

| Benchmark | Fluid-rs (final) | `liquid` 0.26.11 | Winner |
|---|---:|---:|---|
| **Parse** (`product.liquid`) | **1.15 µs** | 25.74 µs | **Fluid-rs 22.4x faster** |
| **ParseBig** (`blogpost.liquid`) | **5.30 µs** | 197.65 µs | **Fluid-rs 37.3x faster** |
| **Render** (100 products) | **13.98 µs** | 131.48 µs | **Fluid-rs 9.4x faster** |
| **ParseAndRender** (100 products) | **15.30 µs** | 160.88 µs | **Fluid-rs 10.5x faster** |
| **Simple Loop** (100 items) | **2.83 µs** | 25.66 µs | **Fluid-rs 9.1x faster** |
| **Nested Loop** (10×10) | **6.32 µs** | 48.84 µs | **Fluid-rs 7.7x faster** |
| **Filter Heavy** (50 items × 4 filters) | **12.85 µs** | 45.94 µs | **Fluid-rs 3.6x faster** |
| **Assign Heavy** (100 items × 5 assigns) | **12.69 µs** | 103.81 µs | **Fluid-rs 8.2x faster** |
| **Conditional** (100 items if/else) | **6.23 µs** | 44.18 µs | **Fluid-rs 7.1x faster** |
| **String Interpolation** (4 vars) | **0.34 µs** | 0.72 µs | **Fluid-rs 2.1x faster** |

**Fluid-rs beats `liquid` on all 10 benchmarks (2.1x to 37.3x faster) and Fluid C# (.NET 10) on all 4 head-to-head benchmarks (1.64x to 2.63x faster).**

---

## Raw Data Files

- `fluid-csharp-benchmark.txt` — Earlier Fluid C# BenchmarkDotNet output
- `baseline-before-tier1.txt` — Fluid-rs criterion output (before optimizations)
- `after-tier1-part1.txt` — After inline scopes + TextSpan + output buffer
- `after-tier1-part2.txt` — After Dict fast path
- `after-tier1-part3.txt` — After number formatting fast path
- `baseline-summary.md` — Structured baseline summary
- `memory-after-tier1-part1.txt` — Memory profile after Tier 1
