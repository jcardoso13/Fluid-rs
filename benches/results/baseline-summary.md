# Baseline Benchmark (Before Tier 1 Optimizations)

Date: 2026-12-21
Machine: Linux x86_64
Rust: 1.100.1

## Fluid-rs Baseline Results

| Benchmark | Time (mean) |
|---|---:|
| Parse (product.liquid) | 1.76 µs |
| ParseBig (blogpost.liquid) | 9.18 µs |
| Render (100 products) | 156.82 µs |
| ParseAndRender (100 products) | 160.07 µs |
| Simple Loop (100 items) | 43.59 µs |
| Nested Loop (10x10) | 68.51 µs |
| Filter Heavy (50 items, 4 filters) | 68.59 µs |
| Assign Heavy (100 items, 5 assigns) | 109.46 µs |
| Conditional (100 items, if/else) | 72.38 µs |
| String Interpolation (4 vars) | 15.45 µs |

## liquid crate (0.26.11) Reference

| Benchmark | Time (mean) |
|---|---:|
| Parse (product.liquid) | 25.44 µs |
| ParseBig (blogpost.liquid) | 196.59 µs |
| Render (100 products) | 135.41 µs |
| ParseAndRender (100 products) | 160.40 µs |
| Simple Loop (100 items) | 24.27 µs |
| Nested Loop (10x10) | 48.92 µs |
| Filter Heavy (50 items, 4 filters) | 45.41 µs |
| Assign Heavy (100 items, 5 assigns) | 101.02 µs |
| Conditional (100 items, if/else) | 42.63 µs |
| String Interpolation (4 vars) | 0.70 µs |

## Fluid C# Published (Apple M4 Pro, different machine)

| Benchmark | Time (mean) | Allocated |
|---|---:|---:|
| Parse | 1.411 µs | 2.45 KB |
| ParseBig | 5.933 µs | 9.3 KB |
| Render | 13.454 µs | 36.28 KB |

Raw output: baseline-before-tier1.txt
