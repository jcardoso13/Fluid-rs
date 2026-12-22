//! JSON→XML conversion matching the WCF `JsonReaderWriterFactory` mapping
//! used by the reference `xml` filter
//! (`XDocument.Load(JsonReaderWriterFactory.CreateJsonReader(...)).ToString()`).
//!
//! Mapping (verified against the reference implementation):
//!
//! * the document root is always `<root type="object">` / `<root type="array">`
//!   / `<root type="…">` for scalars
//! * every element carries a `type` attribute: `object`, `array`, `string`,
//!   `number`, `boolean` or `null`
//! * object properties become child elements named after the key, array items
//!   become `<item>` elements
//! * `null` renders as an explicit empty pair (`<x type="null"></x>`)
//! * keys that are not valid XML names are mangled to
//!   `<a:item xmlns:a="item" item="key" …>` (the WCF reader does this)
//! * like the reference, non-ASCII characters are replaced with `?` first
//!   (the C# side feeds the JSON to the reader as `Encoding.ASCII` bytes)
//! * indentation is two spaces; the port always uses `\n` line endings
//!   (whereas .NET uses the platform newline)

use crate::value::Value;

/// Converts a value to the reference's XML document text.
pub fn to_xml(value: &Value) -> String {
    let mut out = String::new();
    write_element(&mut out, ElementName::Root, value, 0);
    // `XDocument.ToString()` has no trailing newline.
    out.pop();
    out
}

enum ElementName<'a> {
    Root,
    /// A valid element name.
    Named(&'a str),
    /// A key that needs the WCF mangled form (`<a:item …>`).
    Mangled(&'a str),
    /// Array item.
    Item,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Null,
    Boolean,
    Number,
    Str,
    Array,
    Object,
}

impl Kind {
    fn attr(self) -> &'static str {
        match self {
            Kind::Null => "null",
            Kind::Boolean => "boolean",
            Kind::Number => "number",
            Kind::Str => "string",
            Kind::Array => "array",
            Kind::Object => "object",
        }
    }
}

fn kind_of(value: &Value) -> Kind {
    match value {
        // The engine's `json` filter maps the loop helpers to `null`.
        Value::Nil
        | Value::Undefined
        | Value::ForLoop(_)
        | Value::TableRowLoop(_)
        | Value::SelfRef(_)
        | Value::Function(_) => Kind::Null,
        // `BlankValue.ToObjectValue()` / `EmptyValue.ToObjectValue()` are "".
        Value::Blank | Value::Empty => Kind::Str,
        Value::Bool(_) => Kind::Boolean,
        Value::Number(_) | Value::BigNumber(_) => Kind::Number,
        // `JsonSerializer.Serialize(DateTime)` produces an ISO string.
        Value::Str(_) | Value::Date(_) | Value::DateZoned(_) => Kind::Str,
        Value::Array(_) | Value::Range(_) => Kind::Array,
        Value::Dict(_) => Kind::Object,
        Value::Binary(left, _) => kind_of(left),
    }
}

/// `Encoding.ASCII`: every non-ASCII character becomes `?`.
fn ascii_lossy(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_ascii() { c } else { '?' })
        .collect()
}

fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other => out.push(other),
        }
    }
    out
}

fn escape_attr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            other => out.push(other),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// XML → value mapping (the inverse direction)
// ---------------------------------------------------------------------------

/// XML→value mapping used by `capture_xml` and the CloudLiquid XML content
/// reader — the `JsonConvert.SerializeXNode` shape of the reference, after its
/// `"@` → `"_` rename.
///
/// * the root element name becomes the single top-level key
/// * repeated sibling elements collapse into arrays of their values
/// * elements without child elements map to their text (empty text → `""`)
/// * namespaces are stripped from element and attribute names; `xmlns*`
///   declarations are dropped
/// * with `keep_attributes` attributes become `_name` keys and mixed text
///   content is kept under `"#text"`; without it (the `capture_xml` shape,
///   which rebuilds the tree from elements only) attributes and text between
///   child elements are dropped
pub fn from_xml(input: &str, keep_attributes: bool) -> crate::error::Result<crate::value::Value> {
    let root = parse_xml(input)?;
    let mut out = crate::value::Dict::new();
    out.insert(local_name(&root.name), element_to_value(&root, keep_attributes));
    Ok(crate::value::Value::dict(out))
}

/// An XML element: name, attributes and content in document order.
pub struct XmlNode {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub content: Vec<XmlChild>,
    /// True for `<x/>`; the reference's writer keeps the distinction from
    /// `<x></x>`.
    pub self_closed: bool,
}

/// An element's content: nested elements and text in document order.
pub enum XmlChild {
    Element(XmlNode),
    Text(String),
}

impl XmlNode {
    fn elements(&self) -> impl Iterator<Item = &XmlNode> {
        self.content.iter().filter_map(|c| match c {
            XmlChild::Element(e) => Some(e),
            _ => None,
        })
    }

    fn text(&self) -> String {
        self.content
            .iter()
            .filter_map(|c| match c {
                XmlChild::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect()
    }
}

fn local_name(name: &str) -> String {
    match name.rfind(':') {
        Some(pos) => name[pos + 1..].to_string(),
        None => name.to_string(),
    }
}

fn element_to_value(node: &XmlNode, keep_attributes: bool) -> Value {
    let text = node.text();
    if node.elements().next().is_some() {
        let mut obj = crate::value::Dict::new();
        if keep_attributes {
            add_attributes(&mut obj, node);
        }
        // Children grouped by name in order of first appearance; repeated
        // names collapse into arrays.
        let mut names: Vec<String> = Vec::new();
        for child in node.elements() {
            let name = local_name(&child.name);
            if !names.iter().any(|n| *n == name) {
                names.push(name);
            }
        }
        for name in names {
            let matching: Vec<&XmlNode> = node
                .elements()
                .filter(|c| local_name(&c.name) == name)
                .collect();
            let value = if matching.len() == 1 {
                element_to_value(matching[0], keep_attributes)
            } else {
                Value::array(
                    matching
                        .into_iter()
                        .map(|c| element_to_value(c, keep_attributes))
                        .collect(),
                )
            };
            obj.insert(name, value);
        }
        if keep_attributes && !text.trim().is_empty() {
            obj.insert("#text", Value::str(text));
        }
        return Value::dict(obj);
    }

    if keep_attributes && !node.attrs.is_empty() {
        let mut obj = crate::value::Dict::new();
        add_attributes(&mut obj, node);
        if !text.trim().is_empty() {
            obj.insert("#text", Value::str(text));
        }
        return Value::dict(obj);
    }

    Value::str(text)
}

fn add_attributes(obj: &mut crate::value::Dict, node: &XmlNode) {
    for (name, value) in &node.attrs {
        obj.insert(format!("_{}", local_name(name)), Value::str(value.clone()));
    }
}

/// Minimal well-formedness-checked XML scanner (elements, attributes, text,
/// CDATA, comments, processing instructions and doctypes).
fn parse_xml(input: &str) -> crate::error::Result<XmlNode> {
    let chars: Vec<char> = input.chars().collect();
    let mut pos = 0usize;
    let mut open: Vec<XmlNode> = Vec::new();

    while pos < chars.len() {
        if chars[pos] != '<' {
            let start = pos;
            while pos < chars.len() && chars[pos] != '<' {
                pos += 1;
            }
            let text = unescape_xml(&chars[start..pos].iter().collect::<String>());
            if let Some(node) = open.last_mut() {
                node.content.push(XmlChild::Text(text));
            }
            continue;
        }

        // Markup: comment / CDATA / PI / doctype / end tag / start tag.
        if matches_at(&chars, pos, "<!--") {
            pos += 4;
            while pos + 2 < chars.len() && !matches_at(&chars, pos, "-->") {
                pos += 1;
            }
            pos = (pos + 3).min(chars.len());
            continue;
        }
        if matches_at(&chars, pos, "<![CDATA[") {
            pos += 9;
            let start = pos;
            while pos + 2 < chars.len() && !matches_at(&chars, pos, "]]>") {
                pos += 1;
            }
            let text: String = chars[start..pos].iter().collect();
            pos = (pos + 3).min(chars.len());
            if let Some(node) = open.last_mut() {
                node.content.push(XmlChild::Text(text));
            }
            continue;
        }
        if matches_at(&chars, pos, "<?") {
            pos += 2;
            while pos + 1 < chars.len() && !matches_at(&chars, pos, "?>") {
                pos += 1;
            }
            pos = (pos + 2).min(chars.len());
            continue;
        }
        if matches_at(&chars, pos, "<!") {
            // Doctype (possibly with an internal subset).
            pos += 2;
            let mut depth = 0;
            while pos < chars.len() {
                match chars[pos] {
                    '[' => depth += 1,
                    ']' => depth -= 1,
                    '>' if depth <= 0 => break,
                    _ => {}
                }
                pos += 1;
            }
            pos += 1;
            continue;
        }

        if matches_at(&chars, pos, "</") {
            pos += 2;
            let start = pos;
            while pos < chars.len() && chars[pos] != '>' {
                pos += 1;
            }
            let name: String = chars[start..pos].iter().collect::<String>().trim().to_string();
            pos += 1;
            match open.pop() {
                Some(node) => {
                    if local_name(&node.name) != local_name(&name) {
                        return Err(crate::error::LiquidError::parse(format!(
                            "The '{}' start tag and the '{}' end tag do not match.",
                            node.name, name
                        )));
                    }
                    match open.pop() {
                        Some(mut parent) => {
                            parent.content.push(XmlChild::Element(node));
                            open.push(parent);
                        }
                        None => return Ok(node),
                    }
                }
                None => {
                    return Err(crate::error::LiquidError::parse(format!(
                        "The '{}' end tag was found without a corresponding start tag.",
                        name
                    )))
                }
            }
            continue;
        }

        // Start tag or empty element.
        pos += 1;
        let name_start = pos;
        while pos < chars.len() && !matches!(chars[pos], ' ' | '\t' | '\r' | '\n' | '>' | '/') {
            pos += 1;
        }
        let name: String = chars[name_start..pos].iter().collect();
        if name.is_empty() {
            return Err(crate::error::LiquidError::parse(
                "'<' is an invalid start of a name.".to_string(),
            ));
        }
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut empty = false;
        loop {
            while pos < chars.len() && chars[pos].is_whitespace() {
                pos += 1;
            }
            if pos >= chars.len() {
                return Err(unexpected_eof(&open, &chars));
            }
            if matches_at(&chars, pos, "/>") {
                pos += 2;
                empty = true;
                break;
            }
            if chars[pos] == '>' {
                pos += 1;
                break;
            }
            // Attribute.
            let attr_start = pos;
            while pos < chars.len()
                && !matches!(chars[pos], '=' | '>' | '/')
                && !chars[pos].is_whitespace()
            {
                pos += 1;
            }
            let attr_name: String = chars[attr_start..pos].iter().collect();
            while pos < chars.len() && chars[pos].is_whitespace() {
                pos += 1;
            }
            let mut attr_value = String::new();
            if pos < chars.len() && chars[pos] == '=' {
                pos += 1;
                while pos < chars.len() && chars[pos].is_whitespace() {
                    pos += 1;
                }
                let quote = chars.get(pos).copied();
                if matches!(quote, Some('"') | Some('\'')) {
                    let quote = quote.unwrap();
                    pos += 1;
                    let v_start = pos;
                    while pos < chars.len() && chars[pos] != quote {
                        pos += 1;
                    }
                    attr_value = chars[v_start..pos].iter().collect();
                    pos += 1;
                } else {
                    let v_start = pos;
                    while pos < chars.len()
                        && !chars[pos].is_whitespace()
                        && !matches!(chars[pos], '>' | '/')
                    {
                        pos += 1;
                    }
                    attr_value = chars[v_start..pos].iter().collect();
                }
                attr_value = unescape_xml(&attr_value);
            }
            if !attr_name.starts_with("xmlns") {
                attrs.push((attr_name, attr_value));
            }
        }

        let node = XmlNode {
            name,
            attrs,
            content: Vec::new(),
            self_closed: empty,
        };
        if empty {
            match open.pop() {
                Some(mut parent) => {
                    parent.content.push(XmlChild::Element(node));
                    open.push(parent);
                }
                None => return Ok(node),
            }
        } else {
            open.push(node);
        }
    }

    Err(unexpected_eof(&open, &chars))
}

/// The reference's `XmlException` for input that ends before the open elements
/// are closed.
fn unexpected_eof(open: &[XmlNode], chars: &[char]) -> crate::error::LiquidError {
    let unclosed: Vec<&str> = open.iter().map(|n| n.name.as_str()).collect();
    crate::error::LiquidError::parse(format!(
        "Unexpected end of file has occurred. The following elements are not closed: {}. Line 1, position {}.",
        unclosed.join(", "),
        chars.len() + 1
    ))
}

fn matches_at(chars: &[char], pos: usize, text: &str) -> bool {
    text.chars()
        .enumerate()
        .all(|(i, c)| chars.get(pos + i) == Some(&c))
}

/// Re-serializes an XML document the way the reference's `XDocument.ToString()`
/// does (two-space indentation, no declaration): used by CloudLiquid's XML
/// content writer, which parses and normalizes the rendered output.
pub fn normalize_xml(input: &str) -> crate::error::Result<String> {
    let root = parse_xml(input)?;
    let mut out = String::new();
    write_node(&mut out, &root, 0);
    Ok(out)
}

fn write_node(out: &mut String, node: &XmlNode, depth: usize) {
    out.push_str(&"  ".repeat(depth));
    write_open(out, node);
    if node.self_closed {
        return;
    }

    let has_elements = node.elements().next().is_some();
    let pretty = has_elements && node.text().trim().is_empty();
    if pretty {
        for child in &node.content {
            if let XmlChild::Element(element) = child {
                out.push('\n');
                write_node(out, element, depth + 1);
            }
        }
        out.push('\n');
        out.push_str(&"  ".repeat(depth));
    } else {
        for child in &node.content {
            match child {
                XmlChild::Element(element) => write_inline(out, element),
                XmlChild::Text(text) => out.push_str(&escape_text(text)),
            }
        }
    }

    out.push_str("</");
    out.push_str(&node.name);
    out.push('>');
}

fn write_inline(out: &mut String, node: &XmlNode) {
    write_open(out, node);
    if node.self_closed {
        return;
    }
    for child in &node.content {
        match child {
            XmlChild::Element(element) => write_inline(out, element),
            XmlChild::Text(text) => out.push_str(&escape_text(text)),
        }
    }
    out.push_str("</");
    out.push_str(&node.name);
    out.push('>');
}

fn write_open(out: &mut String, node: &XmlNode) {
    out.push('<');
    out.push_str(&node.name);
    for (name, value) in &node.attrs {
        out.push(' ');
        out.push_str(name);
        out.push_str("=\"");
        out.push_str(&escape_attr(value));
        out.push('"');
    }
    if node.self_closed {
        out.push_str(" />");
    } else {
        out.push('>');
    }
}

fn unescape_xml(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        let Some(semi) = tail.find(';') else {
            out.push_str(tail);
            return out;
        };
        let entity = &tail[1..semi];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => {
                if let Some(hex) = entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
                    match u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                        Some(c) => out.push(c),
                        None => {
                            out.push('&');
                            out.push_str(entity);
                            out.push(';');
                        }
                    }
                } else if let Some(dec) = entity.strip_prefix('#') {
                    match dec.parse::<u32>().ok().and_then(char::from_u32) {
                        Some(c) => out.push(c),
                        None => {
                            out.push('&');
                            out.push_str(entity);
                            out.push(';');
                        }
                    }
                } else {
                    out.push('&');
                    out.push_str(entity);
                    out.push(';');
                }
            }
        }
        rest = &tail[semi + 1..];
    }
    out.push_str(rest);
    out
}

/// XML name rules for the ASCII-converted keys (start: letter/`_`, then
/// letters, digits, `.`, `-`, `_`).
fn is_valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// The reference serializes dates like `System.Text.Json`'s round-trip ISO
/// format: no offset suffix for a zero offset, `+HH:MM` otherwise.
fn date_text(value: &crate::value::DateValue) -> String {
    if value.offset().local_minus_utc() == 0 {
        value.format("%Y-%m-%dT%H:%M:%S").to_string()
    } else {
        value.format("%Y-%m-%dT%H:%M:%S%:z").to_string()
    }
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::Nil
        | Value::Undefined
        | Value::ForLoop(_)
        | Value::TableRowLoop(_)
        | Value::SelfRef(_)
        | Value::Function(_) => String::new(),
        Value::Blank | Value::Empty => String::new(),
        Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        Value::Number(n) => n.to_string_value(),
        Value::BigNumber(bn) => bn.render(),
        Value::Str(s) => escape_text(&ascii_lossy(s.as_str())),
        Value::Date(dt) => escape_text(&date_text(dt)),
        Value::DateZoned(dz) => escape_text(&date_text(&dz.0)),
        Value::Binary(left, _) => scalar_text(left),
        Value::Array(_) | Value::Range(_) | Value::Dict(_) => String::new(),
    }
}

fn write_element(out: &mut String, name: ElementName<'_>, value: &Value, depth: usize) {
    let kind = kind_of(value);
    let indent = "  ".repeat(depth);

    let (open, close) = match &name {
        ElementName::Root => {
            let open = format!("{indent}<root type=\"{}\"", kind.attr());
            (open, "</root>".to_string())
        }
        ElementName::Item => {
            let open = format!("{indent}<item type=\"{}\"", kind.attr());
            (open, "</item>".to_string())
        }
        ElementName::Named(key) => {
            let open = format!("{indent}<{key} type=\"{}\"", kind.attr());
            (open, format!("</{key}>"))
        }
        ElementName::Mangled(key) => {
            let open = format!(
                "{indent}<a:item xmlns:a=\"item\" item=\"{}\" type=\"{}\"",
                escape_attr(key),
                kind.attr()
            );
            (open, "</a:item>".to_string())
        }
    };

    match value {
        Value::Array(items) if !items.is_empty() => {
            out.push_str(&open);
            out.push_str(">\n");
            for item in items.iter() {
                write_element(out, ElementName::Item, item, depth + 1);
            }
            out.push_str(&indent);
            out.push_str(&close);
            out.push('\n');
        }
        Value::Dict(dict) if !dict.is_empty() => {
            out.push_str(&open);
            out.push_str(">\n");
            for (key, item) in dict.iter() {
                let ascii_key = ascii_lossy(key);
                let child = if is_valid_name(&ascii_key) {
                    ElementName::Named(&ascii_key)
                } else {
                    ElementName::Mangled(&ascii_key)
                };
                write_element(out, child, item, depth + 1);
            }
            out.push_str(&indent);
            out.push_str(&close);
            out.push('\n');
        }
        _ => {
            // Scalars and empty containers: explicit open/close pair.
            out.push_str(&open);
            out.push('>');
            out.push_str(&scalar_text(value));
            out.push_str(&close);
            out.push('\n');
        }
    }
}
