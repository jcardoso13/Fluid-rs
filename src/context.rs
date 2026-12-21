//! `TemplateOptions` (application-wide configuration) and `TemplateContext`
//! (per-render state: the scope chain, counters, ambient values, and Fluid v3
//! render/interrupt isolation).

use crate::error::{LiquidError, Result, MAX_RECURSION_MESSAGE};
use crate::filters::money::MoneyOptions;
use crate::parser::ParserOptions;
use crate::render::Completion;
use crate::value::{DateValue, Dict, Value};
use chrono::Utc;
use std::collections::HashMap;
use std::sync::Arc;

/// How a scope participates in assignment, mirroring `ScopeBehavior`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeBehavior {
    /// Assignments stay in the new scope.
    Local,
    /// Assignments escape to the nearest enclosing non-WriteThrough scope.
    WriteThrough,
    /// The scope only sees the root scope; assignments stay local.
    Isolated,
}

/// Whitespace trimming configuration (`TrimmingFlags`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrimmingFlags {
    pub tag_left: bool,
    pub tag_right: bool,
    pub output_left: bool,
    pub output_right: bool,
}

/// Loads external templates for `{% include %}` / `{% render %}` / `{% from %}`.
pub trait TemplateLoader: Send + Sync {
    fn load(&self, name: &str) -> Option<String>;
}

/// A loader that resolves names from an in-memory map.
pub struct MemoryLoader {
    pub templates: HashMap<String, String>,
}

impl TemplateLoader for MemoryLoader {
    fn load(&self, name: &str) -> Option<String> {
        self.templates.get(name).cloned()
    }
}

/// A loader that resolves names relative to a root directory.
pub struct FileSystemLoader {
    pub root: std::path::PathBuf,
}

impl TemplateLoader for FileSystemLoader {
    fn load(&self, name: &str) -> Option<String> {
        // Liquid template names are relative; reject path traversal.
        if name.contains("..") || name.starts_with('/') || name.starts_with('\\') {
            return None;
        }
        let path = self.root.join(name);
        std::fs::read_to_string(path).ok()
    }
}

pub struct TemplateOptions {
    pub strict_variables: bool,
    pub strict_filters: bool,
    /// Maximum scope nesting depth. Default 100, 0 disables the check.
    pub max_recursion: usize,
    /// Maximum parser recursion depth (`FluidParserOptions.MaxRecursionDepth`).
    /// Default 200, 0 disables the check.
    pub max_parser_recursion_depth: usize,
    /// Maximum statements/loop iterations. Default 0 (unlimited).
    pub max_steps: usize,
    /// Maximum output size in characters. Default 0 (unlimited).
    pub max_output_size: usize,
    /// Pre-allocated output buffer size in bytes. Default 16384 (16KB).
    /// Maps to Fluid C# `TemplateOptions.WithOutputBufferSize()`.
    pub output_buffer_size: usize,
    /// Maximum materialized collection size. Default 0 (unlimited).
    pub max_collection_size: usize,
    /// Whitespace trimming beyond the explicit `{%-`/`-%}` markers.
    pub trimming: TrimmingFlags,
    /// When false whitespace control stops at the first newline; default true.
    pub greedy: bool,
    /// Values visible to every render (the `TemplateOptions.GlobalValues` scope).
    pub global_values: Dict,
    /// Enables `{% liquid %}`-style inline tags (`FluidParserOptions.AllowLiquidTag`).
    pub allow_liquid_tag: bool,
    /// Enables parenthesized expressions (`FluidParserOptions.AllowParentheses`).
    pub allow_parentheses: bool,
    /// Enables `{% macro %}`, `{% from %}`, and function call syntax `fn(...)`
    /// (`FluidParserOptions.AllowFunctions`).
    pub allow_functions: bool,
    /// Enables identifiers ending in `?` (`FluidParserOptions.AllowTrailingQuestionMark`).
    pub allow_trailing_question_mark: bool,
    /// Enables escape sequences inside string literals (`FluidParserOptions.AllowStringEscapeSequences`).
    pub allow_string_escape_sequences: bool,
    /// `TemplateOptions.JavaScriptEncoder = UnsafeRelaxedJsonEscaping`:
    /// the `json` family of filters escapes only `"`, `\` and control
    /// characters instead of HTML-sensitive and non-ASCII ones.
    pub relaxed_json_escaping: bool,
    /// Currency formatting options used by the opt-in `money*` filters (`TemplateOptions.MoneyOptions`).
    pub money: MoneyOptions,
    /// Default time zone for `date`, `time_zone`, and `"now"`/`"today"` (`TemplateOptions.TimeZone`).
    /// Defaults to `None` (UTC).
    pub time_zone: Option<chrono_tz::Tz>,
    /// Optional clock override for `"now"` / `"today"` (`TemplateOptions.Now`).
    pub now: Option<Arc<dyn Fn() -> DateValue + Send + Sync>>,
    pub loader: Option<Box<dyn TemplateLoader>>,
    pub filters: crate::filters::FilterRegistry,
}

impl Default for TemplateOptions {
    fn default() -> Self {
        TemplateOptions {
            strict_variables: false,
            strict_filters: false,
            max_recursion: 100,
            max_parser_recursion_depth: 200,
            max_steps: 0,
            max_output_size: 0,
            output_buffer_size: 16384,
            max_collection_size: 0,
            trimming: TrimmingFlags::default(),
            greedy: true,
            global_values: Dict::new(),
            allow_liquid_tag: false,
            allow_parentheses: false,
            allow_functions: false,
            allow_trailing_question_mark: false,
            allow_string_escape_sequences: false,
            relaxed_json_escaping: false,
            money: MoneyOptions::default(),
            time_zone: None,
            now: None,
            loader: None,
            filters: crate::filters::FilterRegistry::with_standard_filters(),
        }
    }
}

impl TemplateOptions {
    /// Builds `ParserOptions` reflecting this `TemplateOptions` configuration.
    pub fn parser_options(&self) -> ParserOptions {
        ParserOptions {
            allow_liquid_tag: self.allow_liquid_tag,
            allow_parentheses: self.allow_parentheses,
            allow_functions: self.allow_functions,
            allow_trailing_question_mark: self.allow_trailing_question_mark,
            allow_string_escape_sequences: self.allow_string_escape_sequences,
            max_recursion_depth: self.max_parser_recursion_depth,
            custom_blocks: Vec::new(),
        }
    }

    /// Registers the opt-in Shopify money filters (`money`, `money_with_currency`,
    /// `money_without_currency`, `money_without_trailing_zeros`).
    pub fn with_money_filters(mut self) -> Self {
        crate::filters::money::register(&mut self.filters);
        self
    }

    /// Registers the opt-in Shopify color filters (all 13 `color_*` / `brightness_difference` filters).
    pub fn with_color_filters(mut self) -> Self {
        crate::filters::color::register(&mut self.filters);
        self
    }

    /// Registers the opt-in `random` filter (`NumberFilters.WithRandomFilter`).
    pub fn with_random_filter(mut self) -> Self {
        crate::filters::number::register_random(&mut self.filters);
        self
    }
}

/// Number of inline slots per frame before spilling to HashMap.
/// Matches Fluid C#'s `Scope.InlineCapacity = 3` (loop var, forloop, parentloop).
const INLINE_CAPACITY: usize = 3;

struct Frame {
    /// Inline slots for small scopes — avoids HashMap allocation.
    /// Compared with `eq_ignore_ascii_case` (no allocation on lookup).
    inline_names: [Option<String>; INLINE_CAPACITY],
    inline_values: [Option<Value>; INLINE_CAPACITY],
    inline_count: usize,
    /// Overflow storage — only allocated when inline slots are full.
    values: HashMap<String, Value>,
    parent: usize,
    assignment: usize,
    /// The scope that was current when this frame was entered (restored on exit).
    previous: usize,
}

impl Frame {
    fn new(parent: usize, assignment: usize, previous: usize) -> Self {
        Frame {
            inline_names: [None, None, None],
            inline_values: [None, None, None],
            inline_count: 0,
            values: HashMap::new(),
            parent,
            assignment,
            previous,
        }
    }

    /// Look up a value by name, checking inline slots first (no allocation),
    /// then the overflow HashMap (requires lowercase key).
    fn get(&self, name: &str) -> Option<&Value> {
        // Check inline slots first — case-insensitive, no allocation
        for i in 0..self.inline_count {
            if let Some(ref n) = self.inline_names[i] {
                if n.eq_ignore_ascii_case(name) {
                    return self.inline_values[i].as_ref();
                }
            }
        }
        // Fall back to HashMap — avoid allocation for already-lowercase names
        if !self.values.is_empty() {
            if name.bytes().all(|b| !b.is_ascii_uppercase()) {
                self.values.get(name)
            } else {
                let key = name.to_lowercase();
                self.values.get(&key)
            }
        } else {
            None
        }
    }

    /// Insert or update a value. Uses inline slots first, then HashMap overflow.
    fn insert(&mut self, name: &str, value: Value) {
        // Check if name already exists in inline slots (update in place)
        for i in 0..self.inline_count {
            if let Some(ref n) = self.inline_names[i] {
                if n.eq_ignore_ascii_case(name) {
                    self.inline_values[i] = Some(value);
                    return;
                }
            }
        }
        // Check HashMap overflow — avoid allocation for already-lowercase names
        let is_lower = name.bytes().all(|b| !b.is_ascii_uppercase());
        if !self.values.is_empty() {
            if is_lower {
                if self.values.contains_key(name) {
                    self.values.insert(name.to_string(), value);
                    return;
                }
            } else {
                let key = name.to_lowercase();
                if self.values.contains_key(&key) {
                    self.values.insert(key, value);
                    return;
                }
            }
        }
        // Add to inline slots if available
        if self.inline_count < INLINE_CAPACITY {
            self.inline_names[self.inline_count] = Some(name.to_string());
            self.inline_values[self.inline_count] = Some(value);
            self.inline_count += 1;
        } else {
            // Slots full — spill to HashMap
            if is_lower {
                self.values.insert(name.to_string(), value);
            } else {
                self.values.insert(name.to_lowercase(), value);
            }
        }
    }

    fn contains_key(&self, name: &str) -> bool {
        for i in 0..self.inline_count {
            if let Some(ref n) = self.inline_names[i] {
                if n.eq_ignore_ascii_case(name) {
                    return true;
                }
            }
        }
        if !self.values.is_empty() {
            if name.bytes().all(|b| !b.is_ascii_uppercase()) {
                self.values.contains_key(name)
            } else {
                let key = name.to_lowercase();
                self.values.contains_key(&key)
            }
        } else {
            false
        }
    }

    fn iter(&self) -> impl Iterator<Item = (&String, &Value)> {
        let inline_iter = (0..self.inline_count).filter_map(move |i| {
            match (&self.inline_names[i], &self.inline_values[i]) {
                (Some(n), Some(v)) => Some((n, v)),
                _ => None,
            }
        });
        inline_iter.chain(self.values.iter())
    }
}

const GLOBAL: usize = usize::MAX;

/// Saved state for `{% render %}` isolation (`RenderTagScope`).
pub struct RenderTagGuard {
    scope_index: usize,
    prev_in_render: bool,
    prev_cycle_counters: HashMap<String, usize>,
    prev_ifchanged: Option<String>,
    prev_pending_interrupts: Vec<Completion>,
}

pub struct TemplateContext<'a> {
    pub options: &'a TemplateOptions,
    frames: Vec<Frame>,
    current: usize,
    root: usize,
    global: Dict,
    recursion: usize,
    steps: usize,
    render_depth: usize,
    has_counters: bool,
    pub in_render_tag: bool,
    /// `cycle` counters, keyed like `CycleStatement`'s register keys.
    pub cycle_counters: HashMap<String, usize>,
    /// The last `{% ifchanged %}` output (shared across all ifchanged blocks).
    pub ifchanged_previous: Option<String>,
    /// Pending `break` / `continue` interrupts propagated across `include` arrays.
    pub pending_interrupts: Vec<Completion>,
    /// Parsed templates loaded by `include`/`render`/`from`.
    pub(crate) loaded: std::cell::RefCell<HashMap<String, LoadedTemplate>>,
}

/// A parsed template cached for `include`/`render`/`from`, with its resolved path.
#[derive(Clone)]
pub struct LoadedTemplate(pub Arc<crate::template::Template>, pub String);

impl<'a> TemplateContext<'a> {
    pub fn new(options: &'a TemplateOptions) -> Self {
        let root = Frame::new(GLOBAL, 0, 0);
        TemplateContext {
            options,
            frames: vec![root],
            current: 0,
            root: 0,
            global: options.global_values.clone(),
            recursion: 0,
            steps: 0,
            render_depth: 0,
            has_counters: false,
            in_render_tag: false,
            cycle_counters: HashMap::new(),
            ifchanged_previous: None,
            pending_interrupts: Vec::new(),
            loaded: std::cell::RefCell::new(HashMap::new()),
        }
    }

    /// Returns the current moment in the context's time zone (or UTC).
    pub fn now(&self) -> DateValue {
        if let Some(ref f) = self.options.now {
            return f();
        }
        let utc = Utc::now();
        if let Some(tz) = self.options.time_zone {
            utc.with_timezone(&tz).fixed_offset()
        } else {
            utc.fixed_offset()
        }
    }

    /// Enters a template render, ensuring a template-level scope sits below `root`
    /// so `render` partials and `ShadowWithCounter` isolate template-assigned variables
    /// from host-supplied `RootScope` variables.
    pub fn enter_render(&mut self) {
        if self.render_depth == 0 {
            self.enter_template_scope();
        }
        self.render_depth += 1;
    }

    pub fn exit_render(&mut self) {
        if self.render_depth > 0 {
            self.render_depth -= 1;
            if self.render_depth == 0 {
                self.loaded.borrow_mut().clear();
            }
        }
    }

    pub fn enter_template_scope(&mut self) {
        if self.current == self.root {
            let index = self.frames.len();
            self.frames.push(Frame::new(self.root, index, self.root));
            self.current = index;
        }
    }

    /// Walks the scope chain starting from `scope_idx`; returns `Undefined` when unknown.
    pub fn get_from_scope(&self, scope_idx: usize, name: &str) -> Value {
        let mut idx = scope_idx;
        loop {
            let frame = &self.frames[idx];
            if let Some(v) = frame.get(name) {
                return v.clone();
            }
            if frame.parent == GLOBAL {
                break;
            }
            idx = frame.parent;
        }
        match self.global.get(name) {
            Some(v) => v.clone(),
            None => Value::Undefined,
        }
    }

    /// Walks the scope chain; returns `Undefined` when the name is unknown.
    pub fn get(&self, name: &str) -> Value {
        self.get_from_scope(self.current, name)
    }

    /// Whether increment/decrement counters have been used in this context.
    /// When false, `get_identifier` can skip the shadow_with_counter check.
    pub fn has_counters(&self) -> bool {
        self.has_counters
    }

    /// Walks the scope chain by reference; returns `None` when the name is unknown.
    /// Used by hot-path optimizations to avoid Value clones.
    pub fn get_ref(&self, name: &str) -> Option<&Value> {
        let mut idx = self.current;
        loop {
            let frame = &self.frames[idx];
            if let Some(v) = frame.get(name) {
                return Some(v);
            }
            if frame.parent == GLOBAL {
                break;
            }
            idx = frame.parent;
        }
        self.global.get(name)
    }

    /// Assigns to the current assignment target (see `ScopeBehavior`).
    pub fn set(&mut self, name: &str, value: Value) {
        if !self.has_counters && name.starts_with(INCDEC_PREFIX) {
            self.has_counters = true;
        }
        let target = self.frames[self.current].assignment;
        self.frames[target].insert(name, value);
    }

    /// Assigns into the current scope regardless of the assignment target.
    pub fn set_own(&mut self, name: &str, value: Value) {
        if !self.has_counters && name.starts_with(INCDEC_PREFIX) {
            self.has_counters = true;
        }
        self.frames[self.current].insert(name, value);
    }

    /// Gets a value defined directly on the current scope (not parent scopes).
    pub fn get_own(&self, name: &str) -> Option<Value> {
        self.frames[self.current].get(name).cloned()
    }

    /// Returns all `(name, Value)` pairs defined directly on the current scope.
    pub fn own_values(&self) -> Vec<(String, Value)> {
        self.frames[self.current]
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    pub fn enter_scope(&mut self, behavior: ScopeBehavior) -> Result<usize> {
        if self.options.max_recursion > 0 && self.recursion >= self.options.max_recursion {
            return Err(LiquidError::limit(MAX_RECURSION_MESSAGE));
        }
        self.recursion += 1;
        let previous = self.current;
        let (parent, assignment) = match behavior {
            ScopeBehavior::Local => (self.current, usize::MAX),
            ScopeBehavior::WriteThrough => {
                (self.current, self.frames[self.current].assignment)
            }
            ScopeBehavior::Isolated => (self.root, usize::MAX),
        };
        let index = self.frames.len();
        let assignment = if assignment == usize::MAX { index } else { assignment };
        self.frames.push(Frame::new(parent, assignment, previous));
        self.current = index;
        Ok(index)
    }

    pub fn exit_scope(&mut self, index: usize) {
        debug_assert_eq!(self.current, index);
        self.current = self.frames[index].previous;
        self.frames.truncate(index);
        self.recursion -= 1;
    }

    /// Enters a `{% render %}` isolated scope: isolates variables to `root`, resets
    /// `cycle_counters`, `ifchanged_previous`, and `pending_interrupts`, and disables `include`.
    pub fn enter_render_tag_scope(&mut self) -> Result<RenderTagGuard> {
        let scope_index = self.enter_scope(ScopeBehavior::Isolated)?;
        let prev_in_render = std::mem::replace(&mut self.in_render_tag, true);
        let prev_cycle_counters = std::mem::take(&mut self.cycle_counters);
        let prev_ifchanged = self.ifchanged_previous.take();
        let prev_pending_interrupts = std::mem::take(&mut self.pending_interrupts);
        Ok(RenderTagGuard {
            scope_index,
            prev_in_render,
            prev_cycle_counters,
            prev_ifchanged,
            prev_pending_interrupts,
        })
    }

    pub fn exit_render_tag_scope(&mut self, guard: RenderTagGuard) {
        self.in_render_tag = guard.prev_in_render;
        self.cycle_counters = guard.prev_cycle_counters;
        self.ifchanged_previous = guard.prev_ifchanged;
        self.pending_interrupts = guard.prev_pending_interrupts;
        self.exit_scope(guard.scope_index);
    }

    /// Fluid v3 `TemplateContext.GetFrame(scope)`: returns the first scope under `root`
    /// belonging to the current template or `render` partial.
    pub fn get_frame_id(&self, mut scope_idx: usize) -> usize {
        while scope_idx != self.root {
            let parent = self.frames[scope_idx].parent;
            if parent == GLOBAL || parent == self.root {
                break;
            }
            scope_idx = parent;
        }
        scope_idx
    }

    pub fn current_frame_id(&self) -> usize {
        self.get_frame_id(self.current)
    }

    /// Looks up a member on a `SelfRef(frame_id)` object, matching Fluid v3 `SelfValue.GetValueAsync`.
    pub fn get_self_member(&self, frame_id: usize, name: &str) -> Value {
        let scope_idx = self.resolve_scope_for_frame(frame_id);
        let raw = self.get_from_scope(scope_idx, name);
        let value = self.shadow_with_counter_in(scope_idx, name, raw);
        if !value.is_nil() {
            return value;
        }
        if name.eq_ignore_ascii_case("self") && value.is_undefined() {
            return Value::SelfRef(frame_id);
        }
        Value::Nil
    }

    fn resolve_scope_for_frame(&self, frame_id: usize) -> usize {
        if self.get_frame_id(self.current) == frame_id {
            return self.current;
        }
        let mut idx = self.frames[self.current].previous;
        loop {
            if idx < self.frames.len() && self.get_frame_id(idx) == frame_id {
                return idx;
            }
            if idx == 0 || idx >= self.frames.len() {
                break;
            }
            let prev = self.frames[idx].previous;
            if prev == idx {
                break;
            }
            idx = prev;
        }
        if frame_id < self.frames.len() {
            frame_id
        } else {
            self.root
        }
    }

    /// Pending interrupt helpers for `include` array propagation.
    pub fn has_pending_interrupts(&self) -> bool {
        !self.pending_interrupts.is_empty()
    }

    pub fn push_interrupt(&mut self, completion: Completion) {
        self.pending_interrupts.push(completion);
    }

    pub fn pop_interrupt(&mut self) -> Option<Completion> {
        self.pending_interrupts.pop()
    }

    /// `TemplateContext.IncrementSteps`.
    pub fn increment_steps(&mut self) -> Result<()> {
        self.steps += 1;
        if self.options.max_steps > 0 && self.steps > self.options.max_steps {
            return Err(LiquidError::limit(MAX_RECURSION_MESSAGE));
        }
        Ok(())
    }

    pub fn ensure_collection_size(&self, size: usize) -> Result<()> {
        if self.options.max_collection_size > 0 && size > self.options.max_collection_size {
            return Err(LiquidError::limit(format!(
                "The maximum materialized collection size of {} items has been reached.",
                self.options.max_collection_size
            )));
        }
        Ok(())
    }

    pub fn ensure_output_size(&self, size: usize) -> Result<()> {
        if self.options.max_output_size > 0 && size > self.options.max_output_size {
            return Err(LiquidError::limit(format!(
                "The maximum output size of {} characters has been reached.",
                self.options.max_output_size
            )));
        }
        Ok(())
    }

    /// The `$$incdec$$$` shadow namespace used by `increment`/`decrement`.
    pub fn incdec_key(name: &str) -> String {
        format!("{}{}", INCDEC_PREFIX, name)
    }

    /// Fluid v3 `ShadowWithCounter`: counters shadow root/global/undefined values,
    /// but NOT variables assigned inside the template (even if assigned `nil`).
    pub fn shadow_with_counter(&self, name: &str, value: Value) -> Value {
        if !self.has_counters {
            return value;
        }
        self.shadow_with_counter_in(self.current, name, value)
    }

    fn shadow_with_counter_in(&self, scope_idx: usize, name: &str, value: Value) -> Value {
        if !self.has_counters {
            return value;
        }
        let mut idx = scope_idx;
        while idx != self.root && idx != GLOBAL {
            if self.frames[idx].contains_key(name) {
                return value;
            }
            idx = self.frames[idx].parent;
        }
        let counter = self.get_from_scope(scope_idx, &Self::incdec_key(name));
        if counter.is_nil() {
            value
        } else {
            counter
        }
    }

    /// Resolves an identifier (including `self` fallback and `ShadowWithCounter`).
    pub fn get_identifier(&self, name: &str) -> Value {
        let raw = self.get(name);
        let value = self.shadow_with_counter(name, raw);
        if value.is_undefined() && name.eq_ignore_ascii_case("self") {
            return Value::SelfRef(self.current_frame_id());
        }
        value
    }
}

pub const INCDEC_PREFIX: &str = "$$incdec$$$";
