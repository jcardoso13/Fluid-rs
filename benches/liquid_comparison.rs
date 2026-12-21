//! Benchmark suite comparing Fluid-rs against the `liquid` crate.
//!
//! Mirrors the Fluid (.NET) BenchmarkDotNet suite in `Fluid.Benchmarks`:
//! - Parse: parse the small product.liquid template
//! - ParseBig: parse the larger blogpost.liquid template
//! - Render: render product.liquid with 100 products (pre-parsed)
//! - ParseAndRender: parse + render in one operation
//!
//! Run with: cargo bench

use criterion::{black_box, criterion_group, criterion_main, BenchmarkId, Criterion};
use std::time::Duration;

// Include the same templates used by Fluid (.NET) benchmarks
const PRODUCT_TEMPLATE: &str = include_str!("templates/product.liquid");
const BLOGPOST_TEMPLATE: &str = include_str!("templates/blogpost.liquid");

const PRODUCT_COUNT: usize = 100;

const LOREM: &str = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat. Duis aute irure dolor in reprehenderit in voluptate velit esse cillum dolore eu fugiat nulla pariatur. Excepteur sint occaecat cupidatat non proident, sunt in culpa qui officia deserunt mollit anim id est laborum";

// ---------------------------------------------------------------------------
// Test data: 100 products matching Fluid (.NET) BaseBenchmarks
// Price is i64 (scale=0) to match C#'s `(decimal)(float)i` which produces
// scale-0 integers, not `i as f64` which serializes as scale-1 decimals.
// ---------------------------------------------------------------------------

fn build_products_json() -> serde_json::Value {
    let products: Vec<serde_json::Value> = (0..PRODUCT_COUNT)
        .map(|i| {
            serde_json::json!({
                "name": format!("Name{}", i),
                "price": i as i64,
                "description": LOREM,
            })
        })
        .collect();
    serde_json::json!({ "products": products })
}

// ---------------------------------------------------------------------------
// Fluid-rs benchmarks
// ---------------------------------------------------------------------------

fn bench_fluid_rs_parse(c: &mut Criterion) {
    let mut group = c.benchmark_group("parse");
    group.warm_up_time(Duration::from_millis(500));
    group.measurement_time(Duration::from_secs(3));

    group.bench_function(BenchmarkId::new("fluid-rs", "product"), |b| {
        b.iter(|| {
            let _ = fluid_rs::Template::parse(black_box(PRODUCT_TEMPLATE));
        });
    });

    group.bench_function(BenchmarkId::new("liquid", "product"), |b| {
        let parser = liquid::ParserBuilder::with_stdlib()
            .build()
            .unwrap();
        b.iter(|| {
            let _ = parser.parse(black_box(PRODUCT_TEMPLATE));
        });
    });

    group.finish();
}

fn bench_fluid_rs_parse_big(c: &mut Criterion) {
    let mut group = c.benchmark_group("parse_big");
    group.warm_up_time(Duration::from_millis(500));
    group.measurement_time(Duration::from_secs(3));

    group.bench_function(BenchmarkId::new("fluid-rs", "blogpost"), |b| {
        b.iter(|| {
            let _ = fluid_rs::Template::parse(black_box(BLOGPOST_TEMPLATE));
        });
    });

    group.bench_function(BenchmarkId::new("liquid", "blogpost"), |b| {
        let parser = liquid::ParserBuilder::with_stdlib()
            .build()
            .unwrap();
        b.iter(|| {
            let _ = parser.parse(black_box(BLOGPOST_TEMPLATE));
        });
    });

    group.finish();
}

fn bench_fluid_rs_render(c: &mut Criterion) {
    let mut group = c.benchmark_group("render");
    group.warm_up_time(Duration::from_millis(500));
    group.measurement_time(Duration::from_secs(3));

    let data = build_products_json();

    // Fluid-rs: pre-parse template, pre-build options and data (hoisted outside b.iter)
    let fluid_template = fluid_rs::Template::parse(PRODUCT_TEMPLATE).unwrap();
    let fluid_value = fluid_rs::from_json(&data);
    let fluid_options = fluid_rs::TemplateOptions::default();

    group.bench_function(BenchmarkId::new("fluid-rs", "product_100"), |b| {
        b.iter(|| {
            let mut ctx = fluid_rs::TemplateContext::new(black_box(&fluid_options));
            if let fluid_rs::Value::Dict(d) = &fluid_value {
                for (k, v) in d.iter() {
                    ctx.set(k, v.clone());
                }
            }
            let _ = fluid_template.render(black_box(&mut ctx));
        });
    });

    // liquid: pre-parse template, then render
    let liquid_parser = liquid::ParserBuilder::with_stdlib()
        .build()
        .unwrap();
    let liquid_template = liquid_parser.parse(PRODUCT_TEMPLATE).unwrap();
    let liquid_globals = liquid::object!({
        "products": (0..PRODUCT_COUNT).map(|i| {
            liquid::object!({
                "name": format!("Name{}", i),
                "price": i as i64,
                "description": LOREM,
            })
        }).collect::<Vec<_>>()
    });

    group.bench_function(BenchmarkId::new("liquid", "product_100"), |b| {
        b.iter(|| {
            let _ = liquid_template.render(black_box(&liquid_globals));
        });
    });

    group.finish();
}

fn bench_fluid_rs_parse_and_render(c: &mut Criterion) {
    let mut group = c.benchmark_group("parse_and_render");
    group.warm_up_time(Duration::from_millis(500));
    group.measurement_time(Duration::from_secs(3));

    let data = build_products_json();
    let fluid_value = fluid_rs::from_json(&data);
    let fluid_options = fluid_rs::TemplateOptions::default();

    group.bench_function(BenchmarkId::new("fluid-rs", "product_100"), |b| {
        b.iter(|| {
            let template = fluid_rs::Template::parse(black_box(PRODUCT_TEMPLATE)).unwrap();
            let mut ctx = fluid_rs::TemplateContext::new(black_box(&fluid_options));
            if let fluid_rs::Value::Dict(d) = &fluid_value {
                for (k, v) in d.iter() {
                    ctx.set(k, v.clone());
                }
            }
            let _ = template.render(black_box(&mut ctx));
        });
    });

    let liquid_parser = liquid::ParserBuilder::with_stdlib()
        .build()
        .unwrap();
    let liquid_globals = liquid::object!({
        "products": (0..PRODUCT_COUNT).map(|i| {
            liquid::object!({
                "name": format!("Name{}", i),
                "price": i as i64,
                "description": LOREM,
            })
        }).collect::<Vec<_>>()
    });

    group.bench_function(BenchmarkId::new("liquid", "product_100"), |b| {
        b.iter(|| {
            let template = liquid_parser.parse(black_box(PRODUCT_TEMPLATE)).unwrap();
            let _ = template.render(black_box(&liquid_globals));
        });
    });

    group.finish();
}

// ---------------------------------------------------------------------------
// Additional render scenarios (inspired by Fluid RenderScenarioBenchmarks)
// All scenario data and options are hoisted outside b.iter().
// ---------------------------------------------------------------------------

fn bench_simple_loop(c: &mut Criterion) {
    let mut group = c.benchmark_group("render_simple_loop");
    group.warm_up_time(Duration::from_millis(500));
    group.measurement_time(Duration::from_secs(2));

    let template_src = "{% for item in items %}{{ item }}{% endfor %}";
    let items: Vec<i64> = (0..100).collect();

    // Fluid-rs: hoist template, options, and data
    let fluid_template = fluid_rs::Template::parse(template_src).unwrap();
    let fluid_options = fluid_rs::TemplateOptions::default();
    let fluid_items = fluid_rs::from_json(&serde_json::json!(items));
    group.bench_function(BenchmarkId::new("fluid-rs", "100_items"), |b| {
        b.iter(|| {
            let mut ctx = fluid_rs::TemplateContext::new(black_box(&fluid_options));
            ctx.set("items", fluid_items.clone());
            let _ = fluid_template.render(black_box(&mut ctx));
        });
    });

    // liquid
    let liquid_parser = liquid::ParserBuilder::with_stdlib().build().unwrap();
    let liquid_template = liquid_parser.parse(template_src).unwrap();
    let liquid_globals = liquid::object!({
        "items": items.clone()
    });
    group.bench_function(BenchmarkId::new("liquid", "100_items"), |b| {
        b.iter(|| {
            let _ = liquid_template.render(black_box(&liquid_globals));
        });
    });

    group.finish();
}

fn bench_nested_loop(c: &mut Criterion) {
    let mut group = c.benchmark_group("render_nested_loop");
    group.warm_up_time(Duration::from_millis(500));
    group.measurement_time(Duration::from_secs(2));

    let template_src = "{% for a in outer %}{% for b in inner %}{{ a }}-{{ b }};{% endfor %}{% endfor %}";
    let outer: Vec<i64> = (0..10).collect();
    let inner: Vec<i64> = (0..10).collect();

    // Fluid-rs: hoist everything
    let fluid_template = fluid_rs::Template::parse(template_src).unwrap();
    let fluid_options = fluid_rs::TemplateOptions::default();
    let fluid_outer = fluid_rs::from_json(&serde_json::json!(outer));
    let fluid_inner = fluid_rs::from_json(&serde_json::json!(inner));
    group.bench_function(BenchmarkId::new("fluid-rs", "10x10"), |b| {
        b.iter(|| {
            let mut ctx = fluid_rs::TemplateContext::new(black_box(&fluid_options));
            ctx.set("outer", fluid_outer.clone());
            ctx.set("inner", fluid_inner.clone());
            let _ = fluid_template.render(black_box(&mut ctx));
        });
    });

    // liquid
    let liquid_parser = liquid::ParserBuilder::with_stdlib().build().unwrap();
    let liquid_template = liquid_parser.parse(template_src).unwrap();
    let liquid_globals = liquid::object!({
        "outer": outer.clone(),
        "inner": inner.clone(),
    });
    group.bench_function(BenchmarkId::new("liquid", "10x10"), |b| {
        b.iter(|| {
            let _ = liquid_template.render(black_box(&liquid_globals));
        });
    });

    group.finish();
}

fn bench_filter_heavy(c: &mut Criterion) {
    let mut group = c.benchmark_group("render_filter_heavy");
    group.warm_up_time(Duration::from_millis(500));
    group.measurement_time(Duration::from_secs(2));

    let template_src = "{% for item in items %}{{ item | upcase | truncate: 20 | append: '...' | replace: 'A', 'X' }}|{% endfor %}";
    let items: Vec<String> = (0..50)
        .map(|i| format!("Item number {} with some description text", i))
        .collect();

    // Fluid-rs: hoist everything
    let fluid_template = fluid_rs::Template::parse(template_src).unwrap();
    let fluid_options = fluid_rs::TemplateOptions::default();
    let fluid_items = fluid_rs::from_json(&serde_json::json!(items));
    group.bench_function(BenchmarkId::new("fluid-rs", "50_items_4_filters"), |b| {
        b.iter(|| {
            let mut ctx = fluid_rs::TemplateContext::new(black_box(&fluid_options));
            ctx.set("items", fluid_items.clone());
            let _ = fluid_template.render(black_box(&mut ctx));
        });
    });

    // liquid
    let liquid_parser = liquid::ParserBuilder::with_stdlib().build().unwrap();
    let liquid_template = liquid_parser.parse(template_src).unwrap();
    let liquid_globals = liquid::object!({
        "items": items.clone()
    });
    group.bench_function(BenchmarkId::new("liquid", "50_items_4_filters"), |b| {
        b.iter(|| {
            let _ = liquid_template.render(black_box(&liquid_globals));
        });
    });

    group.finish();
}

fn bench_assign_heavy(c: &mut Criterion) {
    let mut group = c.benchmark_group("render_assign_heavy");
    group.warm_up_time(Duration::from_millis(500));
    group.measurement_time(Duration::from_secs(2));

    let template_src = "{% assign a = 1 %}{% assign b = 2 %}{% assign c = 3 %}{% assign d = 4 %}{% assign e = 5 %}{% for i in items %}{{ a }}{{ b }}{{ c }}{{ d }}{{ e }}{{ i }}{% endfor %}";
    let items: Vec<i64> = (0..100).collect();

    // Fluid-rs: hoist everything
    let fluid_template = fluid_rs::Template::parse(template_src).unwrap();
    let fluid_options = fluid_rs::TemplateOptions::default();
    let fluid_items = fluid_rs::from_json(&serde_json::json!(items));
    group.bench_function(BenchmarkId::new("fluid-rs", "100_items_5_assigns"), |b| {
        b.iter(|| {
            let mut ctx = fluid_rs::TemplateContext::new(black_box(&fluid_options));
            ctx.set("items", fluid_items.clone());
            let _ = fluid_template.render(black_box(&mut ctx));
        });
    });

    // liquid
    let liquid_parser = liquid::ParserBuilder::with_stdlib().build().unwrap();
    let liquid_template = liquid_parser.parse(template_src).unwrap();
    let liquid_globals = liquid::object!({
        "items": items.clone()
    });
    group.bench_function(BenchmarkId::new("liquid", "100_items_5_assigns"), |b| {
        b.iter(|| {
            let _ = liquid_template.render(black_box(&liquid_globals));
        });
    });

    group.finish();
}

fn bench_conditional(c: &mut Criterion) {
    let mut group = c.benchmark_group("render_conditional");
    group.warm_up_time(Duration::from_millis(500));
    group.measurement_time(Duration::from_secs(2));

    let template_src = "{% for item in items %}{% if item > 50 %}{{ item }} is big{% else %}{{ item }} is small{% endif %};{% endfor %}";
    let items: Vec<i64> = (0..100).collect();

    // Fluid-rs: hoist everything
    let fluid_template = fluid_rs::Template::parse(template_src).unwrap();
    let fluid_options = fluid_rs::TemplateOptions::default();
    let fluid_items = fluid_rs::from_json(&serde_json::json!(items));
    group.bench_function(BenchmarkId::new("fluid-rs", "100_items_if_else"), |b| {
        b.iter(|| {
            let mut ctx = fluid_rs::TemplateContext::new(black_box(&fluid_options));
            ctx.set("items", fluid_items.clone());
            let _ = fluid_template.render(black_box(&mut ctx));
        });
    });

    // liquid
    let liquid_parser = liquid::ParserBuilder::with_stdlib().build().unwrap();
    let liquid_template = liquid_parser.parse(template_src).unwrap();
    let liquid_globals = liquid::object!({
        "items": items.clone()
    });
    group.bench_function(BenchmarkId::new("liquid", "100_items_if_else"), |b| {
        b.iter(|| {
            let _ = liquid_template.render(black_box(&liquid_globals));
        });
    });

    group.finish();
}

fn bench_string_interpolation(c: &mut Criterion) {
    let mut group = c.benchmark_group("render_string_interpolation");
    group.warm_up_time(Duration::from_millis(500));
    group.measurement_time(Duration::from_secs(2));

    let template_src = "Hello {{ name }}! You are {{ age }} years old and live in {{ city }}. Your email is {{ email }}.";

    // Fluid-rs: hoist everything
    let fluid_template = fluid_rs::Template::parse(template_src).unwrap();
    let fluid_options = fluid_rs::TemplateOptions::default();
    group.bench_function(BenchmarkId::new("fluid-rs", "4_vars"), |b| {
        b.iter(|| {
            let mut ctx = fluid_rs::TemplateContext::new(black_box(&fluid_options));
            ctx.set("name", fluid_rs::Value::str("Alice"));
            ctx.set("age", fluid_rs::Value::int(30));
            ctx.set("city", fluid_rs::Value::str("Lisbon"));
            ctx.set("email", fluid_rs::Value::str("alice@example.com"));
            let _ = fluid_template.render(black_box(&mut ctx));
        });
    });

    // liquid
    let liquid_parser = liquid::ParserBuilder::with_stdlib().build().unwrap();
    let liquid_template = liquid_parser.parse(template_src).unwrap();
    let liquid_globals = liquid::object!({
        "name": "Alice",
        "age": 30,
        "city": "Lisbon",
        "email": "alice@example.com",
    });
    group.bench_function(BenchmarkId::new("liquid", "4_vars"), |b| {
        b.iter(|| {
            let _ = liquid_template.render(black_box(&liquid_globals));
        });
    });

    group.finish();
}

criterion_group!(
    name = benches;
    config = Criterion::default()
        .sample_size(50)
        .warm_up_time(Duration::from_millis(500))
        .measurement_time(Duration::from_secs(3));
    targets =
        bench_fluid_rs_parse,
        bench_fluid_rs_parse_big,
        bench_fluid_rs_render,
        bench_fluid_rs_parse_and_render,
        bench_simple_loop,
        bench_nested_loop,
        bench_filter_heavy,
        bench_assign_heavy,
        bench_conditional,
        bench_string_interpolation
);

criterion_main!(benches);
