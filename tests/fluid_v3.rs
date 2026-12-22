//! Comprehensive Fluid v3.0.1 feature and behavioral parity tests.

use chrono::{TimeZone, Utc};
use fluid_rs::{
    HtmlEncoder, MemoryLoader, MoneyCurrency, MoneyOptions, Number, ParserOptions, Template,
    TemplateContext, TemplateOptions, Value,
};
use std::collections::HashMap;
use std::sync::Arc;

fn render_with(source: &str, options: &TemplateOptions, setup: impl FnOnce(&mut TemplateContext)) -> String {
    let parser_opts = options.parser_options();
    let template = Template::parse_with(source, parser_opts)
        .unwrap_or_else(|e| panic!("failed to parse `{source}`: {e}"));
    let mut ctx = TemplateContext::new(options);
    setup(&mut ctx);
    template
        .render(&mut ctx)
        .unwrap_or_else(|e| panic!("failed to render `{source}`: {e}"))
}

fn render(source: &str) -> String {
    render_with(source, &TemplateOptions::default(), |_| {})
}

// ============================================================================
// Default new filters: `squish`, `h`
// ============================================================================

#[test]
fn squish_collapses_ascii_whitespace_and_trims_nul() {
    assert_eq!(render("{{ '  hello   world  ' | squish }}"), "hello world");
    assert_eq!(render("{{ 'a\t\n\r\x0c\x0b  b' | squish }}"), "a b");
    // Fluid v3 uses LiquidWhiteSpace (ASCII + NUL trim), leaving Unicode spaces intact
    assert_eq!(render("{{ '\0  a\u{00A0}b  \0' | squish }}"), "a\u{00A0}b");
    assert_eq!(render("{{ '   \t\n  ' | squish }}"), "");
    assert_eq!(render("{{ '' | squish }}"), "");
    assert_eq!(render("{{ nil | squish }}"), "");
}

#[test]
fn h_filter_aliases_escape_and_avoids_double_encoding() {
    assert_eq!(
        render("{{ \"Have you read 'James & the Giant Peach'?\" | h }}"),
        "Have you read &#39;James &amp; the Giant Peach&#39;?"
    );

    // With an HtmlEncoder, `h` and `escape` mark the result Encode=false so
    // it is not double-encoded.
    let options = TemplateOptions::default();
    let tpl = Template::parse("{{ '<div>a & b</div>' | h }}|{{ '<div>a & b</div>' | escape }}").unwrap();
    let mut ctx = TemplateContext::new(&options);
    let rendered = tpl.render_with_encoder(&mut ctx, &HtmlEncoder).unwrap();
    assert_eq!(rendered, "&lt;div&gt;a &amp; b&lt;/div&gt;|&lt;div&gt;a &amp; b&lt;/div&gt;");
}

// ============================================================================
// Opt-in Money filters (`money*`, `MoneyOptions`, `MoneyCurrency`)
// ============================================================================

#[test]
fn money_filters_are_opt_in() {
    let mut opts = TemplateOptions::default();
    opts.strict_filters = true;
    let tpl = Template::parse("{{ 10 | money }}").unwrap();
    let mut ctx = TemplateContext::new(&opts);
    assert!(tpl.render(&mut ctx).is_err());
}

#[test]
fn money_filters_default_usd_and_variants() {
    let opts = TemplateOptions::default().with_money_filters();
    let r = |s: &str| render_with(s, &opts, |_| {});

    assert_eq!(r("{{ 10 | money }}"), "$10.00");
    assert_eq!(r("{{ 0 | money }}"), "$0.00");
    assert_eq!(r("{{ 1134.65 | money }}"), "$1,134.65");
    assert_eq!(r("{{ 1234567.891 | money }}"), "$1,234,567.89");
    assert_eq!(r("{{ 10.005 | money }}"), "$10.01");
    assert_eq!(r("{{ -10 | money }}"), "-$10.00");

    assert_eq!(r("{{ 10 | money_with_currency }}"), "$10.00 USD");
    assert_eq!(r("{{ 1134.65 | money_with_currency }}"), "$1,134.65 USD");

    assert_eq!(r("{{ 10 | money_without_currency }}"), "10.00");
    assert_eq!(r("{{ 1134.65 | money_without_currency }}"), "1,134.65");
    assert_eq!(r("{{ -1134.65 | money_without_currency }}"), "-1,134.65");

    assert_eq!(r("{{ 10 | money_without_trailing_zeros }}"), "$10");
    assert_eq!(r("{{ 10.5 | money_without_trailing_zeros }}"), "$10.50");
    assert_eq!(r("{{ 1134 | money_without_trailing_zeros }}"), "$1,134");
    assert_eq!(r("{{ 1134.65 | money_without_trailing_zeros }}"), "$1,134.65");
    assert_eq!(r("{{ 0 | money_without_trailing_zeros }}"), "$0");

    // Input scale independence
    assert_eq!(r("{{ 31.3 | money }}|{{ 31.30 | money }}|{{ 31.300 | money }}"), "$31.30|$31.30|$31.30");
}

#[test]
fn money_options_currencies_cents_and_formats() {
    // Amounts in cents
    let mut opts = TemplateOptions::default().with_money_filters();
    opts.money.amounts_in_cents = true;
    assert_eq!(render_with("{{ 1450 | money }}|{{ 1000 | money }}|{{ 0 | money }}", &opts, |_| {}), "$14.50|$10.00|$0.00");

    // Configured currency + positional/named override + custom currency + JPY
    let mut opts = TemplateOptions::default().with_money_filters();
    opts.money = MoneyOptions::default()
        .with_currency(MoneyCurrency::new("XYZ", "Ξ", 4));
    opts.money.currency = Some("EUR".to_string());
    let r = |s: &str| render_with(s, &opts, |_| {});
    assert_eq!(r("{{ 10 | money }}"), "€10.00");
    assert_eq!(r("{{ 10 | money_with_currency }}"), "€10.00 EUR");
    assert_eq!(r("{{ 10 | money_with_currency: 'GBP' }}"), "£10.00 GBP");
    assert_eq!(r("{{ 10 | money: currency: 'USD' }}"), "$10.00");
    assert_eq!(r("{{ 10 | money: 'XYZ' }}"), "Ξ10.0000");
    assert_eq!(r("{{ 10 | money: 'ZZZ' }}"), "ZZZ10.00");
    assert_eq!(r("{{ 10 | money: 'JPY' }}|{{ 1234.56 | money: 'JPY' }}"), "¥10|¥1,235");

    // Shopify format placeholders
    let cases = [
        ("{{amount}}", "1,134.65"),
        ("{{amount_no_decimals}}", "1,135"),
        ("{{amount_with_comma_separator}}", "1.134,65"),
        ("{{amount_no_decimals_with_comma_separator}}", "1.135"),
        ("{{amount_with_apostrophe_separator}}", "1'134.65"),
        ("{{amount_no_decimals_with_space_separator}}", "1 135"),
        ("{{amount_with_space_separator}}", "1 134,65"),
        ("{{amount_with_period_and_space_separator}}", "1 134.65"),
        ("${{ amount }}", "$1,134.65"),
        ("{{amount_with_comma_separator}} kr", "1.134,65 kr"),
        ("{{currency_symbol}}{{amount}} {{currency}}", "$1,134.65 USD"),
        ("{{unknown}} {{amount}}", "{{unknown}} 1,134.65"),
        ("no placeholder", "no placeholder"),
    ];
    for (fmt, expected) in cases {
        let mut opts = TemplateOptions::default().with_money_filters();
        opts.money.money_format = Some(fmt.to_string());
        assert_eq!(
            render_with("{{ 1134.65 | money }}", &opts, |_| {}),
            expected,
            "format `{fmt}`"
        );
    }

    let mut opts = TemplateOptions::default().with_money_filters();
    opts.money.money_with_currency_format = Some("{{amount}} {{currency}}".to_string());
    assert_eq!(
        render_with("{{ 1134.65 | money_with_currency }}", &opts, |_| {}),
        "1,134.65 USD"
    );
}

// ============================================================================
// Opt-in Color filters (all 13)
// ============================================================================

#[test]
fn color_filters_are_opt_in() {
    let mut opts = TemplateOptions::default();
    opts.strict_filters = true;
    let tpl = Template::parse("{{ '#fff' | color_to_rgb }}").unwrap();
    let mut ctx = TemplateContext::new(&opts);
    assert!(tpl.render(&mut ctx).is_err());
}

#[test]
fn color_conversions_rgb_hex_hsl() {
    let opts = TemplateOptions::default().with_color_filters();
    let eval = |input: &str, filter: &str| {
        render_with(&format!("{{{{ c | {filter} }}}}"), &opts, |ctx| {
            ctx.set("c", Value::str(input));
        })
    };

    // color_to_rgb
    for (color, expected) in [
        ("#ffffff", "rgb(255, 255, 255)"),
        ("#fff", "rgb(255, 255, 255)"),
        ("#7bb65d", "rgb(123, 182, 93)"),
        ("hsl(100, 38%, 54%)", "rgb(123, 182, 93)"),
        ("hsla(0, 100%, 50%, 0.5)", "rgba(255, 0, 0, 0.5)"),
        ("hsl(120deg, 100%, 50%)", "rgb(0, 255, 0)"),
        ("hsl(100grad, 100%, 50%)", "rgb(128, 255, 0)"),
        ("hsl(1rad, 50%, 50%)", "rgb(191, 186, 64)"),
        ("hsl(.25turn, 100%, 50%)", "rgb(128, 255, 0)"),
        ("hsl(-.75turn, 100%, 50%)", "rgb(128, 255, 0)"),
        ("hsl(-270deg, 100%, 50%)", "rgb(128, 255, 0)"),
        ("hsl(810, 100%, 50%)", "rgb(128, 255, 0)"),
        ("hsla(0DEG, 100%, 50%, 50%)", "rgba(255, 0, 0, 0.5)"),
        ("hsl(0, 150%, 50%, -10%)", "rgba(255, 0, 0, 0)"),
        ("hsla(0, -10%, 150%, 200%)", "rgb(255, 255, 255)"),
        ("hsla(0.5, 77.3%, 49.1%, 0.5)", "rgba(222, 30, 28, 0.5)"),
    ] {
        assert_eq!(eval(color, "color_to_rgb"), expected, "color_to_rgb({color})");
    }

    // color_to_hex
    for (color, expected) in [
        ("rgb(123, 182, 93)", "#7bb65d"),
        ("rgba(123, 182, 93, 0.5)", "#7bb65d"),
        ("rgb( 0, 0    ,0 )", "#000000"),
        ("rgb(0,0,)", ""),
        ("hsl(300, 100%, 25%, 0.5)", "#800080"),
        ("rgb(10.1, 11.2, 11.3, .4)", "#0a0b0b"),
        ("rgba(100%, 50%, 0%, .5)", "#ff8000"),
        ("rgba(+1e2, 2E2, .5, 5e-1)", "#64c801"),
        ("rgb(10.5, 11.5, 12.5)", "#0b0c0d"),
        ("rgb(-1, 256, 1e300)", "#00ffff"),
        ("hsl(.5turn, 100%, 50%)", "#00ffff"),
        ("hsl(2e2grad, 100%, 50%, 50%)", "#00ffff"),
    ] {
        assert_eq!(eval(color, "color_to_hex"), expected, "color_to_hex({color})");
    }

    // color_to_hsl
    for (color, expected) in [
        ("#fff", "hsl(0, 0%, 100%)"),
        ("#800080", "hsl(300, 100%, 25%)"),
        ("rgba(255, 0, 0, 0.5)", "hsla(0, 100%, 50%, 0.5)"),
        ("rgba(124, 26, 1, 0.5)", "hsla(12, 98%, 25%, 0.5)"),
        ("rgba(255, 0, 0, -.5)", "hsla(0, 100%, 50%, 0)"),
        ("rgba(255, 0, 0, 150%)", "hsl(0, 100%, 50%)"),
    ] {
        assert_eq!(eval(color, "color_to_hsl"), expected, "color_to_hsl({color})");
    }
}

#[test]
fn color_extract_modify_adjust_and_metrics() {
    let opts = TemplateOptions::default().with_color_filters();
    let r = |s: &str| render_with(s, &opts, |_| {});

    // color_extract
    assert_eq!(r("{{ '#7bb65d' | color_extract: 'red' }}"), "123");
    assert_eq!(r("{{ '#7bb65d' | color_extract: 'green' }}"), "182");
    assert_eq!(r("{{ '#7bb65d' | color_extract: 'blue' }}"), "93");
    assert_eq!(r("{{ '#7bb65d' | color_extract: 'alpha' }}"), "1");
    assert_eq!(r("{{ '#7bb65d' | color_extract: 'hue' }}"), "100");
    assert_eq!(r("{{ '#7bb65d' | color_extract: 'saturation' }}"), "38");
    assert_eq!(r("{{ '#7bb65d' | color_extract: 'lightness' }}"), "54");
    assert_eq!(r("{{ 'rgba(123, 182, 93, 0.5)' | color_extract: 'alpha' }}"), "0.5");
    assert_eq!(r("{{ 'hsl(-100grad, 50%, 50%)' | color_extract: 'hue' }}"), "270");
    assert_eq!(r("{{ 'hsl(1e300turn, 50%, 50%)' | color_extract: 'hue' }}"), "0");

    // color_modify
    assert_eq!(r("{{ '#7bb65d' | color_modify: 'red', 255 }}"), "#ffb65d");
    assert_eq!(r("{{ '#7bb65d' | color_modify: 'alpha', 0.5 }}"), "rgba(123, 182, 93, 0.5)");
    assert_eq!(r("{{ '#7bb65d' | color_modify: 'hue', 50 }}"), "#b6a75d");
    assert_eq!(r("{{ 'rgb(123, 182, 93)' | color_modify: 'saturation', 50 }}"), "rgb(118, 196, 79)");
    assert_eq!(r("{{ 'hsl(100, 38%, 54%)' | color_modify: 'lightness', 50 }}"), "hsl(100, 38%, 50%)");
    assert_eq!(r("{{ 'hsl(100, 38%, 54%)' | color_modify: 'red', 255 }}"), "hsl(33, 100%, 68%)");

    // saturate / desaturate / lighten / darken
    assert_eq!(r("{{ '#7bb65d' | color_saturate: 30 }}"), "#6fd93a");
    assert_eq!(r("{{ 'hsl(100, 38%, 54%)' | color_saturate: 30 }}"), "hsl(100, 68%, 54%)");
    assert_eq!(r("{{ '#7bb65d' | color_desaturate: 30 }}"), "#879380");
    assert_eq!(r("{{ 'rgb(123, 182, 93)' | color_desaturate: 30 }}"), "rgb(135, 147, 128)");
    assert_eq!(r("{{ '#7bb65d' | color_lighten: 30 }}"), "#d1e6c7");
    assert_eq!(r("{{ 'hsl(100, 38%, 54%)' | color_lighten: 30 }}"), "hsl(100, 38%, 84%)");
    assert_eq!(r("{{ '#7bb65d' | color_darken: 30 }}"), "#355426");
    assert_eq!(r("{{ 'rgb(123, 182, 93)' | color_darken: 30 }}"), "rgb(53, 84, 38)");

    // brightness / color_difference / brightness_difference / color_contrast
    assert_eq!(r("{{ '#7bb65d' | color_brightness }}"), "154.21");
    assert_eq!(r("{{ '#ff0000' | color_difference: '#abcdef' }}"), "528");
    assert_eq!(r("{{ '#fff00f' | brightness_difference: '#0b72ab' }}"), "129");
    assert_eq!(r("{{ '#495859' | color_contrast: '#fffffb' }}"), "7.4");
    assert_eq!(r("{{ 'hsl(183.8, 9.9%, 31.8%)' | color_contrast: '#fffffb' }}"), "7.4");

    // Invalid colors yield empty
    for invalid in ["", "rgb(1, 2)", "rgb(1, 2, 3, .5, .6)", "rgb(NaN, 2, 3)", "rgb(1 2 3 / .5)", "hsl(1rad, 50, 50%)", "#ggg", "#abcd", "#aabbccdd"] {
        assert_eq!(
            render_with("{{ c | color_brightness }}", &opts, |ctx| ctx.set("c", Value::str(invalid))),
            "",
            "invalid color `{invalid}`"
        );
    }
}

// ============================================================================
// Opt-in Random filter (`with_random_filter`)
// ============================================================================

#[test]
fn random_filter_is_opt_in_and_respects_bounds() {
    // Not registered by default
    let mut strict = TemplateOptions::default();
    strict.strict_filters = true;
    let tpl = Template::parse("{{ 0 | random: 1, 5 }}").unwrap();
    let mut ctx = TemplateContext::new(&strict);
    assert!(tpl.render(&mut ctx).is_err());

    // Registered via with_random_filter
    let mut opts = TemplateOptions::default().with_random_filter();
    opts.strict_filters = true;
    assert_eq!(render_with("{{ 0 | random: 7, 7 }}", &opts, |_| {}), "7");

    for (min, max) in [(1i64, 10i64), (-10, -1), (0, 0), (i32::MIN as i64, i32::MIN as i64), (i32::MAX as i64, i32::MAX as i64)] {
        let src = format!("{{{{ 0 | random: {min}, {max} }}}}");
        let tpl = Template::parse(&src).unwrap();
        let mut ctx = TemplateContext::new(&opts);
        for _ in 0..25 {
            let v: i64 = tpl.render(&mut ctx).unwrap().parse().unwrap();
            assert!(v >= min && v <= max, "{v} out of [{min}, {max}]");
        }
    }

    // Arity: random requires exactly 2 arguments in Fluid v3
    let tpl = Template::parse("{{ 0 | random: 5 }}").unwrap();
    let mut ctx = TemplateContext::new(&opts);
    assert!(tpl.render(&mut ctx).is_err());

    // Min > Max is an error
    let tpl = Template::parse("{{ 0 | random: 10, 1 }}").unwrap();
    let mut ctx = TemplateContext::new(&opts);
    assert!(tpl.render(&mut ctx).is_err());
}

// ============================================================================
// Functions, `{% macro %}`, and `{% from %}` (`allow_functions`)
// ============================================================================

#[test]
fn functions_and_macros_require_allow_functions() {
    assert!(Template::parse("{% macro m() %}hi{% endmacro %}").is_err());
    assert!(Template::parse("{% from 'm' import a %}").is_err());
    assert!(Template::parse("{{ a() }}").is_err());
}

#[test]
fn host_functions_positional_named_and_recursive() {
    let mut opts = TemplateOptions::default();
    opts.allow_functions = true;

    // Missing function call defaults to Nil
    assert_eq!(render_with("{{- missing() -}}", &opts, |_| {}), "");

    // Host FunctionValue with positional & named args and recursive invocation
    let result = render_with(
        "{{ a() | append: b() }}|{{ rep('x', 3) }}|{{ rep(c = 'y', r = 2) }}|{{ rep(b(), r = 2) }}",
        &opts,
        |ctx| {
            ctx.set("a", Value::native_function(|_args, _ctx| Ok(Value::str("hello"))));
            ctx.set("b", Value::native_function(|_args, _ctx| Ok(Value::str("world"))));
            ctx.set(
                "rep",
                Value::native_function(|args, _ctx| {
                    let s = args
                        .named("c")
                        .or_else(|| args.items.first().map(|(_, v)| v.clone()))
                        .map(|v| v.to_string_value())
                        .unwrap_or_default();
                    let n = args
                        .named("r")
                        .or_else(|| args.items.get(1).map(|(_, v)| v.clone()))
                        .map(|v| v.to_number().to_i64())
                        .unwrap_or(0)
                        .max(0) as usize;
                    let ch = s.chars().next().map(|c| c.to_string()).unwrap_or_default();
                    Ok(Value::str(ch.repeat(n)))
                }),
            );
        },
    );
    assert_eq!(result, "helloworld|xxx|yy|ww");
}

#[test]
fn macro_definitions_defaults_named_and_extra_arguments() {
    let mut opts = TemplateOptions::default();
    opts.allow_functions = true;
    let r = |s: &str| render_with(s, &opts, |_| {});

    let tpl = "{%- macro hello(first, last='Smith') -%}Hello {{ first | capitalize }} {{ last }}{%- endmacro -%}\
               {{- hello('mike') }} {{ hello(last = 'ros', first = 'sebastien') -}}";
    assert_eq!(r(tpl), "Hello Mike Smith Hello Sebastien ros");

    let macro_def = "{% macro greet(first, last='Smith') %}[{{ first }} {{ last }}]{% endmacro %}";
    for (call, expected) in [
        ("{{ greet('Ann', 'Lee', 'extra') }}", "[Ann Lee]"),
        ("{{ greet(first = 'Ann', last = 'Lee', other = 'x') }}", "[Ann Lee]"),
        ("{{ greet('Ann') }}", "[Ann Smith]"),
        ("{{ greet() }}", "[ Smith]"),
    ] {
        assert_eq!(r(&format!("{macro_def}{call}")), expected, "call `{call}`");
    }

    let m = "{% macro m(a, b='B', c='C') %}[{{ a }}|{{ b }}|{{ c }}]{% endmacro %}";
    for (call, expected) in [
        ("{{ m(c = 3) }}", "[|B|3]"),
        ("{{ m(b = 2) }}", "[|2|C]"),
        ("{{ m(1, c = 3) }}", "[1|B|3]"),
        ("{{ m(c = 3, a = 1) }}", "[1|B|3]"),
        ("{{ m(b = 2, 9) }}", "[|2|C]"),
    ] {
        assert_eq!(r(&format!("{m}{call}")), expected, "call `{call}`");
    }

    // Named argument does not fill position 0
    assert_eq!(
        r("{% macro g(first, last) %}[{{ first }} {{ last }}]{% endmacro %}{{ g(last = 'Lee') }}"),
        "[ Lee]"
    );
    // Zero-arg macro ignores args
    assert_eq!(r("{% macro hi() %}hi{% endmacro %}{{ hi('a', 'b') }}"), "hi");
}

#[test]
fn from_statement_imports_listed_or_all_macros_without_output_or_var_leak() {
    let mut templates = HashMap::new();
    templates.insert(
        "_Macros.liquid".to_string(),
        "{%- assign leaked = 'nope' -%}SHOULD_NOT_RENDER\
         {%- macro hello_world() -%}Hello world!{%- endmacro -%}\
         {%- macro hello(first, last='Doe') -%}Hello {{ first | capitalize }} {{ last }}!{%- endmacro -%}"
            .to_string(),
    );

    let mut opts = TemplateOptions::default();
    opts.allow_functions = true;
    opts.allow_parentheses = true;
    opts.loader = Some(Box::new(MemoryLoader { templates }));

    // Selective import: only `hello_world` is imported, `hello` stays undefined, no output rendered
    assert_eq!(
        render_with(
            "{%- from '_Macros' import hello_world -%}[{{ hello_world() }}][{{ hello('John') }}][{{ leaked }}]",
            &opts,
            |_| {}
        ),
        "[Hello world!][][]"
    );

    // Import multiple listed macros
    assert_eq!(
        render_with(
            "{%- from '_Macros' import hello_world, hello -%}{{ hello_world() }} {{ hello('john') }}",
            &opts,
            |_| {}
        ),
        "Hello world! Hello John Doe!"
    );

    // Bare `{% from '_Macros' %}` imports ALL macros only (no vars, no output)
    assert_eq!(
        render_with(
            "{% from '_Macros' %}{{ hello_world() }} {{ hello('john') }}|{{ leaked }}",
            &opts,
            |_| {}
        ),
        "Hello world! Hello John Doe!|"
    );

    // Missing loader produces runtime error
    let mut no_loader = TemplateOptions::default();
    no_loader.allow_functions = true;
    let tpl = Template::parse_with("{% from '_Macros' import a %}", no_loader.parser_options()).unwrap();
    let mut ctx = TemplateContext::new(&no_loader);
    assert!(tpl.render(&mut ctx).is_err());
}

// ============================================================================
// Parser MaxRecursionDepth protection
// ============================================================================

#[test]
fn parser_max_recursion_depth_protects_all_nested_constructs() {
    let mut opts = ParserOptions::default();
    opts.allow_parentheses = true;
    opts.allow_liquid_tag = true;

    let nested = |kind: &str, depth: usize| -> String {
        match kind {
            "if" => format!("{}x{}", "{% if true %}".repeat(depth), "{% endif %}".repeat(depth)),
            "for" => format!("{}x{}", "{% for i in (1..1) %}".repeat(depth), "{% endfor %}".repeat(depth)),
            "capture" => format!("{}x{}", "{% capture c %}".repeat(depth), "{% endcapture %}".repeat(depth)),
            "case" => format!("{}x{}", "{% case 1 %}{% when 1 %}".repeat(depth), "{% endcase %}".repeat(depth)),
            "liquid" => format!(
                "{{% liquid\n{}echo 'x'\n{}%}}",
                "if true\n".repeat(depth),
                "endif\n".repeat(depth)
            ),
            "parentheses" => format!("{{{{ {}'x'{} }}}}", "(".repeat(depth), ")".repeat(depth)),
            "indexer" => format!("{{{{ a{}{} }}}}", "[a".repeat(depth), "]".repeat(depth)),
            "filters" => format!("{{{{ 'x'{} }}}}", " | downcase".repeat(depth)),
            "and" => format!("{{% if true{} %}}x{{% endif %}}", " and true".repeat(depth)),
            "or" => format!("{{% if false{} %}}x{{% endif %}}", " or false".repeat(depth)),
            _ => unreachable!(),
        }
    };

    for kind in ["if", "for", "capture", "case", "liquid", "parentheses", "indexer", "filters", "and", "or"] {
        // Depth 90 is comfortably within default limit 200.
        let ok_src = nested(kind, 90);
        assert!(
            Template::parse_with(&ok_src, opts.clone()).is_ok(),
            "depth 90 failed for `{kind}`"
        );

        // Depth 250 exceeds default limit 200.
        let deep_src = nested(kind, 250);
        let err = match Template::parse_with(&deep_src, opts.clone()) {
            Ok(_) => panic!("depth 250 should fail for `{kind}`"),
            Err(e) => e,
        };
        assert!(
            err.message.contains("The maximum parser recursion depth of 200 was exceeded"),
            "unexpected error for `{kind}`: {}",
            err.message
        );
    }

    // Disallowed parentheses still hit recursion depth at 500 instead of overflowing stack.
    let shallow = format!("{{{{ {}1{} }}}}", "(".repeat(20), ")".repeat(20));
    assert!(Template::parse(&shallow).is_err());

    let deep = format!("{{{{ {}1{} }}}}", "(".repeat(500), ")".repeat(500));
    let err = match Template::parse(&deep) {
        Ok(_) => panic!("deep parentheses should fail"),
        Err(e) => e,
    };
    assert!(err.message.contains("The maximum parser recursion depth of 200 was exceeded"));
}

// ============================================================================
// `self` object (`SelfDrop`) parity
// ============================================================================

#[test]
fn self_object_matches_fluid_v3_and_shopify_liquid() {
    let mut templates = HashMap::new();
    templates.insert("p.liquid".to_string(), "[{{ v }}]".to_string());
    templates.insert("selfp.liquid".to_string(), "{{ self.x }}|{{ self.v }}|{{ self.s }}".to_string());
    templates.insert("s1.liquid".to_string(), "{%- assign var = 43 -%}{{- other_self.var }}|{{ self.var -}}".to_string());
    templates.insert(
        "nested1.liquid".to_string(),
        "{%- assign x = 2 -%}{%- assign s2 = self -%}{{- outer.x }}/{{ s2.x -}}|{%- render 'nested2', outer: outer, middle: s2 -%}".to_string(),
    );
    templates.insert("nested2.liquid".to_string(), "{%- assign x = 3 -%}{{- outer.x }}/{{ middle.x }}/{{ self.x -}}".to_string());

    let mut opts = TemplateOptions::default();
    opts.loader = Some(Box::new(MemoryLoader { templates }));

    let run = |src: &str| {
        render_with(src, &opts, |ctx| {
            ctx.set("s", Value::str("Hello World"));
            let mut h = fluid_rs::Dict::new();
            h.insert("k".to_string(), Value::str("v"));
            ctx.set("h", Value::dict(h));
            ctx.set("a", Value::Array(Arc::new(vec![Value::int(1), Value::int(2), Value::int(3)])));
        })
    };

    for (src, expected) in [
        ("[{{ self.s }}]|[{{ self['s'] }}]|{% assign x = 1 %}[{{ self.x }}]|{% assign k = 's' %}[{{ self[k] }}]|[{{ [k] }}]", "[Hello World]|[Hello World]|[1]|[Hello World]|[Hello World]"),
        ("{% for i in (1..2) %}[{{ self.i }}]{% endfor %}|{% capture c %}x{% endcapture %}[{{ self.c }}]|{% increment n %}[{{ self.n }}]", "[1][2]|[x]|0[1]"),
        ("{% if self.s %}T{% endif %}|{% if self %}S{% endif %}|{{ self.h.k }}|{{ self.a[0] }}|{% render 'p', v: self.s %}", "T|S|v|1|[Hello World]"),
        ("{% for i in (1..2) %}{{ self.forloop.index }}{% endfor %}|{% decrement d %}[{{ self.d }}]", "12|-1[-1]"),
        ("{% assign v = self %}{{ v.s }}|{% assign z = 3 %}{{ v.z }}|{% if v == self %}E{% endif %}|{{ self.s | upcase }}", "Hello World|3|E|HELLO WORLD"),
        ("[{{ self }}]|[{{ self | size }}]|[{{ self.size }}]|[{{ self.first }}]|[{{ self[1] }}]|[{{ self[nil] }}]|[{{ self.missing }}]", "[Liquid::SelfDrop]|[0]|[]|[]|[]|[]|[]"),
        ("{% assign y = 2 %}[{{ self.self }}][{{ self.self.y }}][{{ self['self'].y }}]|{% assign k = 'self' %}[{{ [k] }}][{{ [k].y }}][{{ ['self']['y'] }}]|{% if self.self == self %}E{% endif %}{% assign v = self %}{% if v.self == v %}V{% endif %}", "[Liquid::SelfDrop][2][2]|[Liquid::SelfDrop][2][2]|EV"),
        ("{% assign y = 2 %}{% assign self = nil %}[{{ self.self }}][{{ ['self'] }}][{{ ['self'].y }}]|{% assign self = 'v' %}[{{ ['self'] }}]", "[][][]|[v]"),
        ("{% if self == self %}1{% endif %}{% if self != self %}2{% endif %}{% if self == empty %}3{% endif %}{% if self == blank %}4{% endif %}{% if self == nil %}5{% endif %}{% if self contains 's' %}6{% endif %}{% if self == s %}7{% endif %}", "1"),
        ("{% for v in self %}[{{ v }}]{% endfor %}|{{ self | default: 'd' }}|{% case self %}{% when self %}W{% else %}X{% endcase %}|{{ 'x' | append: self }}", "|Liquid::SelfDrop|W|xLiquid::SelfDrop"),
        ("{% assign self = 'v' %}[{{ self }}]|{{ self.size }}", "[v]|1"),
        ("{% assign self = nil %}[{{ self.s }}]{% if self %}Y{% endif %}", "[]"),
        ("{% assign x = 'X' %}{% for self in (1..2) %}{{ self }}{% endfor %}|{{ self.x }}|{% capture self %}cap{% endcapture %}{{ self }}", "12|X|cap"),
        ("{% assign x = 1 %}[{% render 'selfp', v: 2 %}]|[{% include 'selfp', v: 2 %}]", "[|2|Hello World]|[1|2|Hello World]"),
        ("{%- assign var = 42 -%}{%- assign s = self -%}{%- render 's1', other_self: s -%}", "42|43"),
        ("{%- assign x = 1 -%}{%- assign s1 = self -%}{{- s1.x -}}|{%- render 'nested1', outer: s1 -%}", "1|1/2|1/2/3"),
    ] {
        assert_eq!(run(src), expected, "self test `{src}`");
    }

    // StrictVariables: `self` is NOT undefined, but `self.missing` IS.
    let mut strict = TemplateOptions::default();
    strict.strict_variables = true;
    assert_eq!(
        render_with("{{ self }}|{{ self.x }}", &strict, |ctx| ctx.set("x", Value::int(1))),
        "Liquid::SelfDrop|1"
    );
    let tpl = Template::parse("{{ self.missing }}").unwrap();
    let mut ctx = TemplateContext::new(&strict);
    assert!(tpl.render(&mut ctx).is_err());
}

// ============================================================================
// BigNumber & LargeNumber parity
// ============================================================================

#[test]
fn large_numbers_and_big_integers_match_fluid_v3() {
    let run = |src: &str| {
        render_with(src, &TemplateOptions::default(), |ctx| {
            ctx.set("items", Value::Array(Arc::new(vec![Value::int(1), Value::int(2), Value::int(3)])));
        })
    };

    // Out-of-range indexing & huge limits/offsets
    assert_eq!(run("[{{ items[9999999999] }}][{{ items[-9999999999] }}][{{ items[2147483648] }}][{{ items[2] }}][{{ items[-1] }}]"), "[][][][3][3]");
    assert_eq!(run("[{{ 'abc' | slice: 99999999999 }}][{{ 'abc' | slice: -99999999999 }}][{{ 'abc' | slice: 1, 99999999999 }}]"), "[][][bc]");
    assert_eq!(run("{% for i in items offset: 99999999999 %}{{ i }}{% else %}none{% endfor %}|{% for i in items limit: 99999999999 %}{{ i }}{% endfor %}"), "none|123");

    // Big integer & big float literals + whitespace control boundaries
    assert_eq!(run("{{ 123456789012345678901234567890 }}|{{ -123456789012345678901234567890 }}"), "123456789012345678901234567890|-123456789012345678901234567890");
    assert_eq!(run("[{{99999999999999999999999999999-}} ]|{%- assign x = -99999999999999999999999999999-%} {{ x }}"), "[99999999999999999999999999999]|-99999999999999999999999999999");
    assert_eq!(run("{{ 99999999999999999999999999999.0 }}|{{ -99999999999999999999999999999.0 }}"), "1.0e+29|-1.0e+29");
    assert_eq!(run("{{ 99999999999999999999999999999 | json }}|{{ 99999999999999999999999999999.0 | json }}"), "\"99999999999999999999999999999\"|1e+29");

    // Exact big integer math & overflow promotion
    assert_eq!(run("{{ 99999999999999999999999999999 | minus: 1 }}|{{ 99999999999999999999999999999 | plus: 1 }}"), "99999999999999999999999999998|100000000000000000000000000000");
    assert_eq!(run("{{ 99999999999999999999999999999 | round: -2 }}|{{ -99999999999999999999999999949 | round: -2 }}|{{ 99999999999999999999999999999 | round: -40 }}"), "100000000000000000000000000000|-99999999999999999999999999900|0");
    assert_eq!(run("{{ 99999999999999999999999999999 | divided_by: 7 }}|{{ -99999999999999999999999999999 | divided_by: 7 }}|{{ 99999999999999999999999999999 | modulo: 7 }}|{{ -7 | modulo: 99999999999999999999999999999 }}"), "14285714285714285714285714285|-14285714285714285714285714286|4|99999999999999999999999999992");
    assert_eq!(run("{{ 79228162514264337593543950335 | plus: 1 }}|{{ -79228162514264337593543950335 | minus: 1 }}|{{ 79228162514264337593543950335 | times: 10 }}|{{ 79228162514264337593543950335 | plus: 1 | minus: 1 }}"), "79228162514264337593543950336|-79228162514264337593543950336|792281625142643375935439503350|79228162514264337593543950335");

    // Ruby Integer#size (byte length, min 8; float has 0)
    assert_eq!(run("{{ 99999999999999999999999999999 | size }}|{{ -99999999999999999999999999999 | size }}|{{ 18446744073709551615 | size }}|{{ 18446744073709551616 | size }}|{{ 79228162514264337593543950335 | size }}|{{ 100000000000000000000000000000.0 | size }}"), "13|13|8|9|12|0");

    // JSON quotes integers outside i64 range
    assert_eq!(run("{{ 9223372036854775807 | json }}|{{ 9223372036854775808 | json }}|{{ -9223372036854775808 | json }}|{{ -9223372036854775809 | json }}"), "9223372036854775807|\"9223372036854775808\"|-9223372036854775808|\"-9223372036854775809\"");

    // Big number comparisons
    assert_eq!(run("{% if 99999999999999999999999999999 > 1 %}a{% endif %}{% if 1 < 99999999999999999999999999999 %}b{% endif %}{% if -99999999999999999999999999999 < 1 %}c{% endif %}{% if 1.5 <= 99999999999999999999999999999.0 %}d{% endif %}"), "abcd");

    // Infinity and NaN errors
    let inf = format!("{}.0", "9".repeat(400));
    assert_eq!(run(&format!("{{{{ {inf} }}}}|{{{{ {inf} | times: -1 }}}}|{{{{ {inf} | plus: 1 }}}}")), "Infinity|-Infinity|Infinity");
    let opts = TemplateOptions::default();
    let mut ctx = TemplateContext::new(&opts);
    assert!(Template::parse(&format!("{{{{ {inf} | ceil }}}}")).unwrap().render(&mut ctx).is_err());
    assert!(Template::parse(&format!("{{{{ {inf} | minus: {inf} }}}}")).unwrap().render(&mut ctx).is_err());
}

// ============================================================================
// Fluid v3 Parser Options & Shopify-Parity Engine / Filter Semantics
// ============================================================================

#[test]
fn trailing_question_mark_option() {
    assert!(Template::parse("{{ product.empty? }}").is_err());

    let mut opts = TemplateOptions::default();
    opts.allow_trailing_question_mark = true;
    let res = render_with(
        "{% if product.empty? %}{{ product.empty? }}{% endif %}",
        &opts,
        |ctx| {
            let mut obj = fluid_rs::Dict::new();
            obj.insert("empty".to_string(), Value::Bool(true));
            ctx.set("product", Value::dict(obj));
        },
    );
    assert_eq!(res, "true");
}

#[test]
fn string_escape_sequences_option() {
    // Default false: \" ends the string literal -> parse error; \n stays literal
    assert!(Template::parse(r#"{{ "a\"b" }}"#).is_err());
    assert_eq!(render(r#"{{ "a\nb" }}"#), r"a\nb");

    // Enabled: escape sequences are decoded
    let mut opts = TemplateOptions::default();
    opts.allow_string_escape_sequences = true;
    assert_eq!(render_with(r#"{{ "a\"b" }}|{{ "a\nb" }}"#, &opts, |_| {}), "a\"b|a\nb");
}

#[test]
fn ruby_string_to_number_and_math_parity() {
    assert_eq!(render("{{ '12abc' | plus: 0 }}|{{ '1-' | plus: 0 }}|{{ '1e2' | plus: 0 }}|{{ '3.5kg' | times: 2 }}|{{ '-' | plus: 0 }}"), "12|1|1|6|0");
    assert_eq!(render("{{ ' 7 ' | plus: 1 }}|{{ '+5' | plus: 0 }}|{{ '1_000' | plus: 0 }}|{{ '1__0' | plus: 0 }}|{{ '_1' | plus: 0 }}"), "8|5|1000|1|0");
    assert_eq!(render("{{ ' 2.5 ' | plus: 1 }}|{{ '-1.5' | plus: 0 }}|{{ '+1.5' | plus: 0 }}|{{ '1.5.2' | plus: 0 }}|{{ '2.50' | plus: 0 }}"), "3.5|-1.5|1|1|2.5");
    assert_eq!(render("{{ '.5' | plus: 0 }}|{{ '-.5' | plus: 0 }}|{{ '.5' | round }}|{{ '.5' | times: 2 }}|{{ '1.0e-06' | modulo: 3 }}|{{ '2.5x' | modulo: 3 }}|{{ '.' | modulo: 2 }}|{{ ' 2.5 ' | modulo: 2 }}"), "0|0|0|0|1|2|0|0.5");
    assert_eq!(render("{{ 2.75 | round: 1.5 }}|{{ 2.75 | round: 1.9 }}|{{ 2.75 | round: '1.5' }}|{{ 1234.5 | round: -1.5 }}|{{ 2.75 | round: -0.5 }}"), "2.8|2.8|2.8|1230|3");
    assert_eq!(render("{{ 9.123456789 | times: 0 }}|{{ 1234566789.5 | times: 0 }}|{{ 1234566789.5 | times: nil }}|{{ 0 | times: 1234566789.5 }}|{{ 5 | times: 0 }}"), "0.0|0.0|0.0|0.0|0");
}

#[test]
fn short_circuit_logical_operators_and_range_values() {
    // Short-circuit avoids evaluating RHS with strict_variables enabled
    let mut strict = TemplateOptions::default();
    strict.strict_variables = true;
    assert_eq!(render_with("{% if false and missing %}Y{% else %}N{% endif %}", &strict, |_| {}), "N");
    assert_eq!(render_with("{% if true or missing %}Y{% else %}N{% endif %}", &strict, |_| {}), "Y");

    // Range values as first-class values
    assert_eq!(render("{% assign r = (1..3) %}{{ r }}|{{ r.first }}|{{ r.last }}|{{ r.size }}"), "1..3|1|3|3");
    assert_eq!(render("{% assign r = (1..3) %}{% if r == (1..3) %}eq{% endif %}{% if r contains 2 %}in{% endif %}"), "eqin");
}

#[test]
fn time_zone_and_now_options() {
    let mut opts = TemplateOptions::default();
    opts.time_zone = Some(chrono_tz::America::New_York);
    opts.now = Some(Arc::new(|| Utc.with_ymd_and_hms(2026, 1, 15, 18, 30, 0).unwrap().fixed_offset()));

    // "now" uses custom clock and context time zone (EST = -0500 in January)
    assert_eq!(
        render_with("{{ 'now' | date: '%Y-%m-%d %H:%M %z %Z' }}", &opts, |_| {}),
        "2026-01-15 13:30 -0500 EST"
    );
    // time_zone filter converts to another IANA zone
    assert_eq!(
        render_with("{{ 'now' | time_zone: 'Asia/Tokyo' | date: '%Y-%m-%d %H:%M %z %Z' }}", &opts, |_| {}),
        "2026-01-16 03:30 +0900 JST"
    );
}

#[test]
fn number_public_api_roundtrip() {
    let n = Number::from_f64(12.5);
    assert_eq!(n.to_string_value(), "12.5");
}

#[test]
fn truncate_unicode_and_direct_write_parity() {
    // Multi-byte UTF-8: byte length != char length ("café!" is 5 chars, 6 bytes)
    assert_eq!(render("{{ 'café!' | truncate: 5 }}"), "café!");
    assert_eq!(render("{{ 'café!!' | truncate: 5 }}"), "ca...");
    assert_eq!(render("{{ 'café!!' | truncate: 5, '…' }}"), "café…");
    assert_eq!(render("{{ '日本語テスト' | truncate: 5 }}"), "日本...");
    assert_eq!(render("{{ '日本語テスト' | truncate: 2 }}"), "...");
    assert_eq!(render("{{ 'hello world' | truncate: 8, '' }}"), "hello wo");
    // Direct-write filter output must match assign-then-output identically
    assert_eq!(
        render("{% assign s = 'café!!' | truncate: 5, '…' %}{{ s }}|{{ 'café!!' | truncate: 5, '…' }}"),
        "café…|café…"
    );
}

#[test]
fn forloop_copy_on_write_and_nested_parentloop() {
    // Saving `forloop` in an outer variable must capture that iteration's snapshot
    // (copy-on-write via Arc::make_mut), not mutate previous snapshots.
    assert_eq!(
        render(
            "{% for x in (1..3) %}{% if forloop.index == 1 %}{% assign first_snap = forloop %}{% endif %}{{ forloop.index }}{% endfor %}:{{ first_snap.index }}:{{ first_snap.first }}"
        ),
        "123:1:true"
    );

    // Outer loop never mentions `forloop` directly, only inner loop references `parentloop`.
    assert_eq!(
        render(
            "{% for a in (1..2) %}{% for b in (1..2) %}{{ forloop.parentloop.index }}-{{ forloop.index }};{% endfor %}{% endfor %}"
        ),
        "1-1;1-2;2-1;2-2;"
    );

    // Loop body with > 6 local variables overflows inline Frame storage cleanly.
    assert_eq!(
        render(
            "{% for i in (1..2) %}{% assign a = i %}{% assign b = i | plus: 1 %}{% assign c = i | plus: 2 %}{% assign d = i | plus: 3 %}{% assign e = i | plus: 4 %}{% assign f = i | plus: 5 %}{% assign g = i | plus: 6 %}{{ a }},{{ g }};{% endfor %}"
        ),
        "1,7;2,8;"
    );
}

#[test]
fn non_identity_encoder_direct_write_filters() {
    let opts = TemplateOptions::default();
    let tpl = Template::parse(
        "{{ '<b>hello world</b>' | truncate: 10 }}|{{ '  <a>  ' | strip }}|{{ '<b>' | append: 'c' }}|{{ 'b>' | prepend: '<' }}|{{ 'a&b' | replace: 'b', '<c>' }}|{{ '<b>' | raw }}|{{ '<b>' | escape }}|{{ 42 }}",
    )
    .unwrap();
    let mut ctx = TemplateContext::new(&opts);
    let rendered = tpl.render_with_encoder(&mut ctx, &fluid_rs::HtmlEncoder).unwrap();
    assert_eq!(
        rendered,
        "&lt;b&gt;hell...|&lt;a&gt;|&lt;b&gt;c|&lt;b&gt;|a&amp;&lt;c&gt;|<b>|&lt;b&gt;|42"
    );
}

#[test]
fn byte_slice_parser_utf8_whitespace_and_operators() {
    // Non-ASCII text, strings, and vertical-tab (\x0B) blank-block suppression
    assert_eq!(render("{% if true %}\x0B{% assign x = 'café' %}\x0B{% endif %}{{ x }}"), "café");
    assert_eq!(render("héllo {{ 'wörld' | upcase }} 🌍"), "héllo WÖRLD 🌍");

    // Multi-byte Unicode with allow_string_escape_sequences = true
    let mut opts = TemplateOptions::default();
    opts.allow_string_escape_sequences = true;
    assert_eq!(
        render_with(r#"{{ "café\n日本語\"ok\"" }}"#, &opts, |_| {}),
        "café\n日本語\"ok\""
    );

    // Invalid doubled operators (`>>`, `<<`) must fail to parse cleanly
    assert!(Template::parse("{% if 1 >> 2 %}x{% endif %}").is_err());
    assert!(Template::parse("{% if 1 << 2 %}x{% endif %}").is_err());
}
