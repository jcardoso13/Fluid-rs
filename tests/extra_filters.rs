//! Behavioral tests for the `extra_filters` port (CloudLiquid `DataFilters`).
//!
//! The expected values were captured from the reference implementation
//! (.NET / Fluid) and are intentionally literal.

use fluid_rs::{Template, TemplateContext, TemplateOptions, Value};

fn options() -> TemplateOptions {
    let mut options = TemplateOptions::default();
    fluid_rs::extra_filters::register_filters(&mut options);
    options
}

/// Renders `template` with `json` as the model (plus `data`).
fn render(template: &str, json: &str) -> String {
    let options = options();
    let parsed = Template::parse(template).expect("template parses");
    let mut context = TemplateContext::new(&options);
    let value = fluid_rs::from_json(&serde_json::from_str(json).expect("valid json"));
    if let Value::Dict(dict) = &value {
        for (key, item) in dict.iter() {
            context.set(key, item.clone());
        }
    }
    context.set("data", value);
    parsed.render(&mut context).expect("renders")
}

fn render_err(template: &str, _json: &str) -> String {
    let options = options();
    let parsed = Template::parse(template).expect("template parses");
    let mut context = TemplateContext::new(&options);
    parsed
        .render(&mut context)
        .expect_err("expected a render error")
        .message()
        .to_string()
}

// ---------------------------------------------------------------------------
// strings
// ---------------------------------------------------------------------------

#[test]
fn padleft_and_padright() {
    assert_eq!(render(r#"{{ "ab" | padleft: 5, "*" }}"#, "{}"), "***ab");
    assert_eq!(render(r#"{{ "ab" | padright: 5, "*" }}"#, "{}"), "ab***");
    // Truncation does not happen; wider input is returned unchanged.
    assert_eq!(render(r#"{{ "abcdef" | padleft: 3, "*" }}"#, "{}"), "abcdef");
    // Width is a truncated integer.
    assert_eq!(render(r#"{{ "ab" | padleft: 5.9, "0" }}"#, "{}"), "000ab");
    // Missing pad char crashes the reference.
    assert_eq!(
        render_err(r#"{{ "ab" | padleft: 5 }}"#, "{}"),
        "Index was outside the bounds of the array."
    );
    assert_eq!(
        render_err(r#"{{ "ab" | padright: -2, "0" }}"#, "{}"),
        "Non-negative number required. (Parameter 'totalWidth')"
    );
}

#[test]
fn secret_reads_environment_variables() {
    std::env::set_var("LIQUIDGUI_TEST_SECRET", "s3cr3t");
    assert_eq!(
        render(r#"{{ "LIQUIDGUI_TEST_SECRET" | secret }}"#, "{}"),
        "s3cr3t"
    );
    // Unset variables render as the empty string.
    assert_eq!(
        render(r#"{{ "LIQUIDGUI_TEST_MISSING" | secret }}"#, "{}"),
        ""
    );
}

#[test]
fn json_no_brackets_strips_first_and_last_character() {
    assert_eq!(
        render(r#"{{ obj | json_no_brackets }}"#, r#"{"obj": {"a": 1}}"#),
        "\"a\":1"
    );
    assert_eq!(render(r#"{{ "x" | json_no_brackets }}"#, "{}"), "x");
    // Quirks: "null" -> "ul", "30.5" -> "0."
    assert_eq!(render("{{ nothing | json_no_brackets }}", "{}"), "ul");
    assert_eq!(render("{{ 30.5 | json_no_brackets }}", "{}"), "0.");
    // One-character JSON throws in the reference.
    assert_eq!(
        render_err("{{ 5 | json_no_brackets }}", "{}"),
        "Index and length must refer to a location within the string."
    );
}

#[test]
fn is_null_or_empty_returns_string_or_empty() {
    assert_eq!(render(r#"{{ "" | is_null_or_empty }}"#, "{}"), "");
    assert_eq!(render(r#"{{ "x" | is_null_or_empty }}"#, "{}"), "x");
    assert_eq!(render("{{ nothing | is_null_or_empty }}", "{}"), "");
}

// ---------------------------------------------------------------------------
// xml
// ---------------------------------------------------------------------------

#[test]
fn xml_matches_the_wcf_mapping() {
    let out = render(
        "{{ obj | xml }}",
        r#"{
            "obj": {
                "name": "Ada & <b>",
                "age": 30.5,
                "active": true,
                "note": null,
                "tags": ["a", 2, false, null, {"k": "v"}],
                "nested": {"x": 1, "y": [1, 2]}
            }
        }"#,
    );
    let expected = concat!(
        "<root type=\"object\">\n",
        "  <name type=\"string\">Ada &amp; &lt;b&gt;</name>\n",
        "  <age type=\"number\">30.5</age>\n",
        "  <active type=\"boolean\">true</active>\n",
        "  <note type=\"null\"></note>\n",
        "  <tags type=\"array\">\n",
        "    <item type=\"string\">a</item>\n",
        "    <item type=\"number\">2</item>\n",
        "    <item type=\"boolean\">false</item>\n",
        "    <item type=\"null\"></item>\n",
        "    <item type=\"object\">\n",
        "      <k type=\"string\">v</k>\n",
        "    </item>\n",
        "  </tags>\n",
        "  <nested type=\"object\">\n",
        "    <x type=\"number\">1</x>\n",
        "    <y type=\"array\">\n",
        "      <item type=\"number\">1</item>\n",
        "      <item type=\"number\">2</item>\n",
        "    </y>\n",
        "  </nested>\n",
        "</root>",
    );
    assert_eq!(out, expected);
}

#[test]
fn xml_edge_cases() {
    // Scalar roots.
    assert_eq!(
        render(r#"{{ "text" | xml }}"#, "{}"),
        "<root type=\"string\">text</root>"
    );
    assert_eq!(render("{{ 42 | xml }}", "{}"), "<root type=\"number\">42</root>");
    assert_eq!(render("{{ true | xml }}", "{}"), "<root type=\"boolean\">true</root>");
    assert_eq!(render("{{ nil | xml }}", "{}"), "<root type=\"null\"></root>");

    // Empty containers keep explicit pairs.
    assert_eq!(render("{{ o | xml }}", r#"{"o": {}}"#), "<root type=\"object\"></root>");
    assert_eq!(render("{{ o | xml }}", r#"{"o": []}"#), "<root type=\"array\"></root>");

    // Non-ASCII is ASCII-lossy (Encoding.ASCII on the reference side).
    assert_eq!(
        render(r#"{{ t | xml }}"#, r#"{"t": "çãо"}"#),
        "<root type=\"string\">???</root>"
    );

    // Keys that are not valid XML names are mangled like the WCF reader.
    let out = render(r#"{{ o | xml }}"#, r#"{"o": {"a b": 1}}"#);
    assert_eq!(
        out,
        concat!(
            "<root type=\"object\">\n",
            "  <a:item xmlns:a=\"item\" item=\"a b\" type=\"number\">1</a:item>\n",
            "</root>",
        )
    );
}

#[test]
fn xml_dates_become_iso_strings() {
    // Model strings stay strings (`type="string"`), like the reference.
    assert_eq!(
        render(r#"{{ o | xml }}"#, r#"{"o": {"when": "2026-03-01T12:34:56"}}"#),
        "<root type=\"object\">\n  <when type=\"string\">2026-03-01T12:34:56</when>\n</root>"
    );
    // Date *values* serialize to the same ISO form.
    assert_eq!(
        render(r#"{{ when | date | xml }}"#, r#"{"when": "2026-03-01T12:34:56"}"#),
        "<root type=\"string\">2026-03-01T12:34:56</root>"
    );
}

// ---------------------------------------------------------------------------
// introspection
// ---------------------------------------------------------------------------

#[test]
fn liquidcontains_uses_contains_semantics() {
    assert_eq!(render(r#"{{ "hello" | liquidcontains: "ell" }}"#, "{}"), "true");
    assert_eq!(render(r#"{{ "a1b" | liquidcontains: 1 }}"#, "{}"), "true");
    assert_eq!(render("{{ list | liquidcontains: 1 }}", r#"{"list": [1, 2]}"#), "true");
    // Type-sensitive equality for arrays.
    assert_eq!(render("{{ list | liquidcontains: \"1\" }}", r#"{"list": [1, 2]}"#), "false");
    // Dictionaries check string key presence in Fluid v3 (Ruby Hash#include?).
    assert_eq!(render("{{ o | liquidcontains: \"a\" }}", r#"{"o": {"a": 1}}"#), "true");
    assert_eq!(render("{{ o | liquidcontains: \"z\" }}", r#"{"o": {"a": 1}}"#), "false");
}

#[test]
fn datatype_reports_fluidvalues_names() {
    let cases = [
        ("nothing", "Nil"),
        ("true", "Boolean"),
        ("12", "Number"),
        ("\"x\"", "String"),
        ("list", "Array"),
        ("obj", "Dictionary"),
        ("blank", "Blank"),
        ("empty", "Empty"),
    ];
    for (expr, expected) in cases {
        let template = format!("{{{{ {expr} | datatype }}}}");
        assert_eq!(
            render(&template, r#"{"obj": {"a": 1}, "list": [1]}"#),
            expected,
            "datatype of {expr}"
        );
    }
    // Dates are `DateTime`.
    assert_eq!(
        render("{{ d | date | datatype }}", r#"{"d": "2026-03-01T00:00:00"}"#),
        "DateTime"
    );
}

#[test]
fn string_filter_mimics_convert_to_string() {
    assert_eq!(render("{{ true | string }}", "{}"), "True");
    assert_eq!(render("{{ false | string }}", "{}"), "False");
    assert_eq!(render("{{ 12.45 | string }}", "{}"), "12.45");
    assert_eq!(render(r#"{{ "hi" | string }}"#, "{}"), "hi");
    assert_eq!(render("{{ nothing | string }}", "{}"), "");
    assert_eq!(render("{{ list | string }}", r#"{"list": [1, 2]}"#), "System.Object[]");
    assert_eq!(
        render("{{ o | string }}", r#"{"o": {"a": 1}}"#),
        "System.Collections.Generic.Dictionary`2[System.String,System.Object]"
    );
}

#[test]
fn convert_to_number_and_is_loop() {
    assert_eq!(render(r#"{{ "42.5" | convert_to_number }}"#, "{}"), "42.5");
    assert_eq!(render("{{ nothing | convert_to_number }}", "{}"), "0");
    assert_eq!(render("{{ list | is_loop }}", r#"{"list": [1]}"#), "true");
    assert_eq!(render(r#"{{ "abc" | is_loop }}"#, "{}"), "false");
    assert_eq!(render("{{ obj | is_loop }}", r#"{"obj": {}}"#), "false");
}

// ---------------------------------------------------------------------------
// structures
// ---------------------------------------------------------------------------

#[test]
fn clear_nulls_drops_nulls_recursively() {
    let out = render(
        "{{ o | clear_nulls | json }}",
        r#"{"o": {"keep": 1, "drop": null, "nested": {"x": null, "y": 2}, "list": [null, 3]}}"#,
    );
    assert_eq!(
        out,
        r#"{"keep":1,"nested":{"y":2},"list":[3]}"#
    );
    // Non-dictionaries pass through unchanged.
    assert_eq!(render("{{ list | clear_nulls | json }}", r#"{"list": [null, 1]}"#), "[null,1]");
}

#[test]
fn object_and_list_builders() {
    assert_eq!(
        render(r#"{{ "v" | create_object: "k" | json }}"#, "{}"),
        r#"{"k":"v"}"#
    );
    assert_eq!(render(r#"{{ "v" | create_object: "" | json }}"#, "{}"), "{}");
    assert_eq!(render(r#"{{ 7 | create_list | json }}"#, "{}"), "[7]");
    assert_eq!(render("{{ nothing | create_list | json }}", "{}"), "[]");
    // Blank is a non-null object in the reference, so it is kept (its `json`
    // form is `null` because of the engine's own json mapping).
    assert_eq!(render("{{ blank | create_list | size }}", "{}"), "1");
}

#[test]
fn list_add_and_remove() {
    let model = r#"{"list": [1, 2]}"#;
    assert_eq!(render("{{ list | add_to_list: 3 | json }}", model), "[1,2,3]");
    // unique: skip an equal element.
    assert_eq!(
        render("{{ list | add_to_list: 2, true | json }}", model),
        "[1,2]"
    );
    assert_eq!(
        render("{{ list | add_to_list: 3, true | json }}", model),
        "[1,2,3]"
    );
    // nullInsert: whether nulls may be appended.
    assert_eq!(render("{{ list | add_to_list: nil | json }}", model), "[1,2]");
    assert_eq!(
        render("{{ list | add_to_list: nil, false, true | json }}", model),
        "[1,2,null]"
    );
    // Value equality, not reference equality.
    assert_eq!(
        render("{{ list | add_to_list: 2, true | json }}", model),
        "[1,2]"
    );
    // remove_from_list: first occurrence.
    assert_eq!(render("{{ list | remove_from_list: 1 | json }}", model), "[2]");
    assert_eq!(render("{{ list | remove_from_list: 9 | json }}", model), "[1,2]");
}

#[test]
fn property_filters() {
    let model = r#"{"o": {"a": 1, "b": 2}}"#;
    assert_eq!(
        render("{{ o | remove_property: \"a\" | json }}", model),
        r#"{"b":2}"#
    );
    // Case-insensitive key matching.
    assert_eq!(
        render("{{ o | remove_property: \"A\" | json }}", model),
        r#"{"b":2}"#
    );
    assert_eq!(
        render("{{ o | add_property: \"c\", 3 | json }}", model),
        r#"{"a":1,"b":2,"c":3}"#
    );
    // set_property is the same filter: it overwrites.
    assert_eq!(
        render("{{ o | set_property: \"a\", 9 | json }}", model),
        r#"{"a":9,"b":2}"#
    );
    // Non-dictionaries and null pass through.
    assert_eq!(render("{{ list | add_property: \"a\", 1 | json }}", r#"{"list": [1]}"#), "[1]");
    assert_eq!(render("{{ nothing | set_property: \"a\", 1 | json }}", "{}"), "null");
}

#[test]
fn coalesce_picks_the_first_non_null() {
    let model = r#"{"empty": ""}"#;
    assert_eq!(render("{{ empty | coalesce: \"fallback\" }}", model), "");
    assert_eq!(render("{{ nothing | coalesce: nil, \"x\", \"y\" }}", model), "x");
    assert_eq!(render("{{ nothing | coalesce: nil }}", model), "");
}

#[test]
fn log_passes_the_input_through() {
    assert_eq!(render(r#"{{ "ping" | log | upcase }}"#, "{}"), "PING");
}

// ---------------------------------------------------------------------------
// format_date_time
// ---------------------------------------------------------------------------

#[test]
fn format_date_time_matches_the_reference_cultures() {
    let model = r#"{"when": "2026-03-01T12:34:56"}"#;
    let cases = [
        (r#"yyyy-MM-dd HH:mm:ss"#, "pt-PT", "2026-03-01 12:34:56"),
        (r#"dddd, dd MMMM"#, "pt-PT", "domingo, 01 março"),
        ("g", "pt-PT", "01/03/2026 12:34"),
        ("d", "pt-PT", "01/03/2026"),
        ("D", "pt-PT", "domingo, 1 de março de 2026"),
        ("MMM yyyy", "pt-PT", "mar. 2026"),
        ("ddd", "pt-PT", "domingo"),
        ("MMMM", "pt-PT", "março"),
        ("dddd, dd MMMM", "en-US", "Sunday, 01 March"),
        ("D", "en-US", "Sunday, March 1, 2026"),
        ("D", "de-DE", "Sonntag, 1. März 2026"),
        ("D", "fr-FR", "dimanche 1 mars 2026"),
        ("MMMM", "es-ES", "marzo"),
        ("MMMM", "it-IT", "marzo"),
    ];
    for (format, locale, expected) in cases {
        let template = format!(
            "{{{{ when | format_date_time: \"{format}\", \"{locale}\" }}}}"
        );
        assert_eq!(render(&template, model), expected, "{format} [{locale}]");
    }
}

#[test]
fn format_date_time_quirks() {
    // A nil input returns nil.
    assert_eq!(render("{{ nothing | format_date_time: \"yyyy\" | json }}", "{}"), "null");
    // Unparseable input raises the reference's FormatException message.
    assert_eq!(
        render_err(r#"{{ "not a date" | format_date_time: "yyyy" }}"#, "{}"),
        "String was not recognized as a valid DateTime."
    );
    // Dates may arrive as values, not only strings.
    assert_eq!(
        render(r#"{{ when | format_date_time: "yyyy-MM-dd", "en-US" }}"#, r#"{"when": "2026-03-01T12:34:56"}"#),
        "2026-03-01"
    );
}
