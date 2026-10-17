//! Behavioral tests for the `extra_tags` port (CloudLiquid `capture_json` and
//! `capture_xml`).
//!
//! The expected values were captured from the reference implementation
//! (.NET / CloudLiquid `FluidEngine`) and are intentionally literal.

use liquid_rust::{ParserOptions, Template, TemplateContext, TemplateOptions, Value};

fn options() -> TemplateOptions {
    let mut options = TemplateOptions::default();
    liquid_rust::extra_filters::register_filters(&mut options);
    options
}

fn parser_options() -> ParserOptions {
    let mut parser_options = ParserOptions::default();
    liquid_rust::extra_tags::register_tags(&mut parser_options);
    parser_options
}

/// Renders `template` (with the extra tags registered) and an empty model.
fn render(template: &str) -> String {
    let options = options();
    let parsed = Template::parse_with(template, parser_options()).expect("template parses");
    let mut context = TemplateContext::new(&options);
    parsed.render(&mut context).expect("renders")
}

/// Renders `template` and returns the error message.
fn render_err(template: &str) -> String {
    let options = options();
    let parsed = Template::parse_with(template, parser_options()).expect("template parses");
    let mut context = TemplateContext::new(&options);
    parsed
        .render(&mut context)
        .expect_err("expected a render error")
        .message()
        .to_string()
}

// ---------------------------------------------------------------------------
// capture_json
// ---------------------------------------------------------------------------

#[test]
fn capture_json_reads_values() {
    assert_eq!(
        render(r#"{% capture_json t %}{"TEST_TAG":"HELLO_WORLD"}{% endcapture_json %}[{{ t.TEST_TAG }}][{{ t.MISSING }}]"#),
        "[HELLO_WORLD][]"
    );
    assert_eq!(
        render(r#"{% capture_json t %}{"b":true,"n":1234,"f":12.34,"a":[1,2,3],"o":{"x":"y"},"z":null}{% endcapture_json %}[{{ t.b }}][{{ t.n }}][{{ t.f }}][{{ t.a[1] }}][{{ t.o.x }}][{{ t.z }}][{{ t.z | datatype }}]"#),
        "[true][1234][12.34][2][y][][Nil]"
    );
    assert_eq!(
        render(r#"{% capture_json t %}{"a":1}{% endcapture_json %}[{{ t | datatype }}][{{ t.a | datatype }}]"#),
        "[Dictionary][Number]"
    );
    assert_eq!(
        render(r#"{% capture_json t %}{"a":1,"b":"x"}{% endcapture_json %}{{ t | json }}"#),
        r#"{"a":1,"b":"x"}"#
    );
    assert_eq!(
        render(r#"{% capture_json t %}{}{% endcapture_json %}[{{ t.size }}]"#),
        "[0]"
    );
    assert_eq!(
        render(r#"{% capture_json t %}{"o":{"deep":{"k":"v"}}}{% endcapture_json %}[{{ t.o.deep.k }}]"#),
        "[v]"
    );
    // `null` stays null inside the structure.
    assert_eq!(
        render(r#"{% capture_json t %}{"a":[null,1],"b":{"c":null}}{% endcapture_json %}{{ t | json }}"#),
        r#"{"a":[null,1],"b":{"c":null}}"#
    );
    // Strings are not HTML-encoded on output.
    assert_eq!(
        render(r#"{% capture_json t %}{"a":"<b>"}{% endcapture_json %}[{{ t.a }}]"#),
        "[<b>]"
    );
}

#[test]
fn capture_json_renders_its_body_first() {
    assert_eq!(
        render(r#"{% assign x = "42" %}{% capture_json t %}{"n":{{ x }}}{% endcapture_json %}[{{ t.n }}]"#),
        "[42]"
    );
    // Whitespace around the JSON is fine.
    assert_eq!(
        render("{% capture_json t %}\n  {\"a\": 1}\n{% endcapture_json %}[{{ t.a }}]"),
        "[1]"
    );
}

#[test]
fn capture_json_coerces_iso_dates() {
    assert_eq!(
        render(r#"{% capture_json t %}{"d":"2026-03-01T12:34:56","d2":"2026-03-01"}{% endcapture_json %}[{{ t.d | datatype }}][{{ t.d }}][{{ t.d2 | datatype }}]"#),
        "[DateTime][2026-03-01 12:34:56Z][DateTime]"
    );
}

#[test]
fn capture_json_errors() {
    // Only JSON objects are supported.
    assert_eq!(
        render_err("{% capture_json t %}[1,2]{% endcapture_json %}"),
        "Error parsing JSON: [1,2]JsonTokenType was of type StartArray, only objects are supported"
    );
    assert_eq!(
        render_err("{% capture_json t %}42{% endcapture_json %}"),
        "Error parsing JSON: 42JsonTokenType was of type Number, only objects are supported"
    );
    // Duplicate keys are rejected like `Dictionary.Add`.
    assert_eq!(
        render_err(r#"{% capture_json t %}{"a":1,"a":2}{% endcapture_json %}"#),
        "Error parsing JSON: {\"a\":1,\"a\":2}An item with the same key has already been added. Key: a"
    );
    // Malformed input keeps the reference's message prefix (the trailing text
    // comes from the JSON reader and differs between implementations).
    assert!(
        render_err("{% capture_json t %}not json{% endcapture_json %}")
            .starts_with("Error parsing JSON: not json"),
        "{}",
        render_err("{% capture_json t %}not json{% endcapture_json %}")
    );
}

// ---------------------------------------------------------------------------
// capture_xml
// ---------------------------------------------------------------------------

#[test]
fn capture_xml_reads_values() {
    assert_eq!(
        render("{% capture_xml t %}<root><testTag>Hello World</testTag></root>{% endcapture_xml %}[{{ t.root.testTag }}]"),
        "[Hello World]"
    );
    assert_eq!(
        render("{% capture_xml t %}<root><nested><Tag>Value</Tag></nested></root>{% endcapture_xml %}[{{ t.root.nested.Tag }}]"),
        "[Value]"
    );
    // Repeated siblings collapse into an array of strings.
    assert_eq!(
        render("{% capture_xml t %}<root><items><item>1</item><item>2</item></items></root>{% endcapture_xml %}[{{ t.root.items.item[0] }}][{{ t.root.items.item[1] }}][{{ t.root.items.item.size }}]"),
        "[1][2][2]"
    );
    assert_eq!(
        render("{% capture_xml t %}<root><a>1</a><b><c>x</c></b></root>{% endcapture_xml %}{{ t | json }}"),
        r#"{"root":{"a":"1","b":{"c":"x"}}}"#
    );
    assert_eq!(
        render("{% capture_xml t %}<root><a>1</a></root>{% endcapture_xml %}[{{ t | datatype }}][{{ t.root | datatype }}]"),
        "[Dictionary][Dictionary]"
    );
}

#[test]
fn capture_xml_drops_attributes_comments_and_mixed_text() {
    // Attributes are dropped (the tag rebuilds the tree from elements only).
    assert_eq!(
        render(r#"{% capture_xml t %}<root><a b="1">x</a></root>{% endcapture_xml %}[{{ t.root.a }}][{{ t.root.a.size }}]"#),
        "[x][1]"
    );
    assert_eq!(
        render("{% capture_xml t %}<root><!-- hi --><a>x</a></root>{% endcapture_xml %}[{{ t.root.a }}]"),
        "[x]"
    );
    // Text next to child elements is dropped entirely.
    assert_eq!(
        render(r##"{% capture_xml t %}<root>text<a>x</a></root>{% endcapture_xml %}[{{ t.root.text }}][{{ t.root.a }}][{{ t.root["#text"] }}][{{ t | json }}]"##),
"[][x][][{\"root\":{\"a\":\"x\"}}]"
    );
    // Text is not trimmed.
    assert_eq!(
        render("{% capture_xml t %}<root><a>  spaced  </a></root>{% endcapture_xml %}[{{ t.root.a }}]"),
        "[  spaced  ]"
    );
}

#[test]
fn capture_xml_empty_elements_and_namespaces() {
    // Empty elements are empty strings.
    assert_eq!(
        render("{% capture_xml t %}<root><e></e><f/></root>{% endcapture_xml %}[{{ t.root.e | datatype }}][{{ t.root.f | datatype }}][{{ t | json }}]"),
        "[String][String][{\"root\":{\"e\":\"\",\"f\":\"\"}}]"
    );
    // Namespace prefixes are stripped.
    assert_eq!(
        render(r#"{% capture_xml t %}<root xmlns:p="urn:x"><p:child>v</p:child></root>{% endcapture_xml %}[{{ t.root.child }}]"#),
        "[v]"
    );
}

#[test]
fn capture_xml_errors() {
    assert_eq!(
        render_err("{% capture_xml t %}<root>{% endcapture_xml %}"),
        "Unexpected end of file has occurred. The following elements are not closed: root. Line 1, position 7."
    );
}

// ---------------------------------------------------------------------------
// registration is opt-in
// ---------------------------------------------------------------------------

#[test]
fn tags_are_unknown_without_registration() {
    let err = Template::parse("{% capture_json t %}{}{% endcapture_json %}")
        .err()
        .expect("unknown tag without registration");
    assert!(
        err.message().contains("Unknown tag 'capture_json'"),
        "{err:?}"
    );
}

#[test]
fn json_import_variants_differ_on_dates() {
    // `from_json` keeps strings; `from_json_dated` (the reference converter
    // used by the capture tag) coerces ISO-8601 strings.
    let json: serde_json::Value = serde_json::from_str(r#"{"d":"2026-03-01"}"#).unwrap();
    assert!(matches!(liquid_rust::from_json(&json), Value::Dict(_)));
    let Value::Dict(dict) = liquid_rust::from_json(&json) else {
        panic!("dict");
    };
    assert!(matches!(dict.get("d"), Some(Value::Str(_))));
    let Value::Dict(dict) = liquid_rust::from_json_dated(&json) else {
        panic!("dict");
    };
    assert!(matches!(dict.get("d"), Some(Value::Date(_))));
}
