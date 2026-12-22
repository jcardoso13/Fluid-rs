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

impl TrimmingFlags {
    #[inline]
    pub fn is_none(&self) -> bool {
        !self.tag_left && !self.tag_right && !self.output_left && !self.output_right
    }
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
/// 6 slots covers root/template scopes with several variables and assigns
/// without allocating a HashMap.
const INLINE_CAPACITY: usize = 6;

/// Number of inline frames stored directly on `TemplateContext` before spilling
/// to `overflow_frames` (root + template + outer loop + inner loop).
const INLINE_FRAMES: usize = 4;

/// Scope variable key — avoids String allocation for static keys (`"forloop"`,
/// `"parentloop"`) and AST-shared keys (loop variable `Arc<str>`).
pub(crate) enum FrameKey {
    Static(&'static str),
    Shared(Arc<str>),
    Owned(String),
}

impl FrameKey {
    #[inline]
    fn as_str(&self) -> &str {
        match self {
            FrameKey::Static(s) => s,
            FrameKey::Shared(s) => s,
            FrameKey::Owned(s) => s,
        }
    }
}

struct Frame {
    /// Inline slots for small scopes — avoids HashMap allocation.
    /// Compared with `eq_ignore_ascii_case` (no allocation on lookup).
    inline_names: [Option<FrameKey>; INLINE_CAPACITY],
    inline_values: [Option<Value>; INLINE_CAPACITY],
    inline_count: usize,
    /// Overflow storage — boxed lazily only when inline slots are full (8 bytes when None).
    values: Option<Box<HashMap<String, Value>>>,
    parent: usize,
    assignment: usize,
    /// The scope that was current when this frame was entered (restored on exit).
    previous: usize,
}

impl Frame {
    #[inline]
    fn new(parent: usize, assignment: usize, previous: usize) -> Self {
        Frame {
            inline_names: [None, None, None, None, None, None],
            inline_values: [None, None, None, None, None, None],
            inline_count: 0,
            values: None,
            parent,
            assignment,
            previous,
        }
    }

    #[inline]
    fn clear(&mut self) {
        for i in 0..self.inline_count {
            self.inline_names[i] = None;
            self.inline_values[i] = None;
        }
        self.inline_count = 0;
        if self.values.is_some() {
            self.values = None;
        }
    }

    /// Look up a value by name, checking inline slots first (no allocation),
    /// then the overflow HashMap (requires lowercase key).
    #[inline]
    fn get(&self, name: &str) -> Option<&Value> {
        for i in 0..self.inline_count {
            if let Some(ref n) = self.inline_names[i] {
                if n.as_str().eq_ignore_ascii_case(name) {
                    return self.inline_values[i].as_ref();
                }
            }
        }
        if let Some(ref map) = self.values {
            if name.bytes().all(|b| !b.is_ascii_uppercase()) {
                map.get(name)
            } else {
                let key = name.to_lowercase();
                map.get(&key)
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
                if n.as_str().eq_ignore_ascii_case(name) {
                    self.inline_values[i] = Some(value);
                    return;
                }
            }
        }
        // Check HashMap overflow — avoid allocation for already-lowercase names
        let is_lower = name.bytes().all(|b| !b.is_ascii_uppercase());
        if let Some(ref mut map) = self.values {
            if is_lower {
                if let Some(slot) = map.get_mut(name) {
                    *slot = value;
                    return;
                }
            } else {
                let key = name.to_lowercase();
                if let Some(slot) = map.get_mut(&key) {
                    *slot = value;
                    return;
                }
            }
        }
        // Add to inline slots if available
        if self.inline_count < INLINE_CAPACITY {
            self.inline_names[self.inline_count] = Some(FrameKey::Owned(name.to_string()));
            self.inline_values[self.inline_count] = Some(value);
            self.inline_count += 1;
        } else {
            // Slots full — spill to boxed HashMap
            let map = self.values.get_or_insert_with(|| Box::new(HashMap::new()));
            if is_lower {
                map.insert(name.to_string(), value);
            } else {
                map.insert(name.to_lowercase(), value);
            }
        }
    }

    /// Initializes the next inline slot on a freshly created frame without
    /// scanning or allocating a `String`.
    #[inline]
    fn push_inline_slot(&mut self, key: FrameKey, value: Value) -> usize {
        let slot = self.inline_count;
        debug_assert!(slot < INLINE_CAPACITY);
        self.inline_names[slot] = Some(key);
        self.inline_values[slot] = Some(value);
        self.inline_count = slot + 1;
        slot
    }

    fn contains_key(&self, name: &str) -> bool {
        for i in 0..self.inline_count {
            if let Some(ref n) = self.inline_names[i] {
                if n.as_str().eq_ignore_ascii_case(name) {
                    return true;
                }
            }
        }
        if let Some(ref map) = self.values {
            if name.bytes().all(|b| !b.is_ascii_uppercase()) {
                map.contains_key(name)
            } else {
                let key = name.to_lowercase();
                map.contains_key(&key)
            }
        } else {
            false
        }
    }

    fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        let inline_iter = (0..self.inline_count).filter_map(move |i| {
            match (&self.inline_names[i], &self.inline_values[i]) {
                (Some(n), Some(v)) => Some((n.as_str(), v)),
                _ => None,
            }
        });
        let map_iter = self
            .values
            .iter()
            .flat_map(|m| m.iter().map(|(k, v)| (k.as_str(), v)));
        inline_iter.chain(map_iter)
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
    prev_for_continue_inline: [(usize, Option<Arc<str>>, i64); 2],
    prev_for_continue_inline_len: usize,
    prev_for_continue_overflow: Vec<(usize, Arc<str>, i64)>,
}

pub struct TemplateContext<'a> {
    pub options: &'a TemplateOptions,
    inline_frames: [Frame; INLINE_FRAMES],
    frame_len: usize,
    overflow_frames: Vec<Frame>,
    current: usize,
    root: usize,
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
    /// Inline storage for `{% for ... offset: continue %}` state so loops never
    /// allocate `format!` keys or pollute `Frame` inline slots.
    for_continue_inline: [(usize, Option<Arc<str>>, i64); 2],
    for_continue_inline_len: usize,
    for_continue_overflow: Vec<(usize, Arc<str>, i64)>,
    /// Parsed templates loaded by `include`/`render`/`from`.
    pub(crate) loaded: std::cell::RefCell<Option<HashMap<String, LoadedTemplate>>>,
}

/// A parsed template cached for `include`/`render`/`from`, with its resolved path.
#[derive(Clone)]
pub struct LoadedTemplate(pub Arc<crate::template::Template>, pub String);

impl<'a> TemplateContext<'a> {
    pub fn new(options: &'a TemplateOptions) -> Self {
        TemplateContext {
            options,
            inline_frames: [
                Frame::new(GLOBAL, 0, 0),
                Frame::new(0, 1, 0),
                Frame::new(0, 0, 0),
                Frame::new(0, 0, 0),
            ],
            frame_len: 1,
            overflow_frames: Vec::new(),
            current: 0,
            root: 0,
            recursion: 0,
            steps: 0,
            render_depth: 0,
            has_counters: false,
            in_render_tag: false,
            cycle_counters: HashMap::new(),
            ifchanged_previous: None,
            pending_interrupts: Vec::new(),
            for_continue_inline: [(0, None, 0), (0, None, 0)],
            for_continue_inline_len: 0,
            for_continue_overflow: Vec::new(),
            loaded: std::cell::RefCell::new(None),
        }
    }

    #[inline]
    fn frame(&self, idx: usize) -> &Frame {
        if idx < INLINE_FRAMES {
            &self.inline_frames[idx]
        } else {
            &self.overflow_frames[idx - INLINE_FRAMES]
        }
    }

    #[inline]
    fn frame_mut(&mut self, idx: usize) -> &mut Frame {
        if idx < INLINE_FRAMES {
            &mut self.inline_frames[idx]
        } else {
            &mut self.overflow_frames[idx - INLINE_FRAMES]
        }
    }

    #[inline]
    fn push_frame(&mut self, parent: usize, assignment: usize, previous: usize) -> usize {
        let index = self.frame_len;
        if index < INLINE_FRAMES {
            let f = &mut self.inline_frames[index];
            f.inline_count = 0;
            f.parent = parent;
            f.assignment = assignment;
            f.previous = previous;
        } else {
            self.overflow_frames
                .push(Frame::new(parent, assignment, previous));
        }
        self.frame_len = index + 1;
        index
    }

    #[inline]
    fn truncate_frames(&mut self, new_len: usize) {
        if self.frame_len > INLINE_FRAMES {
            if new_len >= INLINE_FRAMES {
                self.overflow_frames.truncate(new_len - INLINE_FRAMES);
                self.frame_len = new_len;
                return;
            }
            self.overflow_frames.clear();
        }
        let end = self.frame_len.min(INLINE_FRAMES);
        for i in new_len..end {
            self.inline_frames[i].clear();
        }
        self.frame_len = new_len;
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
                if let Some(ref mut map) = *self.loaded.borrow_mut() {
                    map.clear();
                }
            }
        }
    }

    pub fn enter_template_scope(&mut self) {
        if self.current == self.root {
            let index = self.frame_len;
            self.push_frame(self.root, index, self.root);
            self.current = index;
        }
    }

    /// Walks the scope chain starting from `scope_idx`; returns `Undefined` when unknown.
    pub fn get_from_scope(&self, scope_idx: usize, name: &str) -> Value {
        let mut idx = scope_idx;
        loop {
            let frame = self.frame(idx);
            if let Some(v) = frame.get(name) {
                return v.clone();
            }
            if frame.parent == GLOBAL {
                break;
            }
            idx = frame.parent;
        }
        match self.options.global_values.get(name) {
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
    #[inline]
    pub fn has_counters(&self) -> bool {
        self.has_counters
    }

    /// Walks the scope chain by reference; returns `None` when the name is unknown.
    /// Used by hot-path optimizations to avoid Value clones.
    #[inline]
    pub fn get_ref(&self, name: &str) -> Option<&Value> {
        let mut idx = self.current;
        loop {
            let frame = self.frame(idx);
            if let Some(v) = frame.get(name) {
                return Some(v);
            }
            if frame.parent == GLOBAL {
                break;
            }
            idx = frame.parent;
        }
        if self.options.global_values.is_empty() {
            None
        } else {
            self.options.global_values.get(name)
        }
    }

    /// Assigns to the current assignment target (see `ScopeBehavior`).
    pub fn set(&mut self, name: &str, value: Value) {
        if !self.has_counters && name.starts_with(INCDEC_PREFIX) {
            self.has_counters = true;
        }
        let target = self.frame(self.current).assignment;
        self.frame_mut(target).insert(name, value);
    }

    /// Assigns into the current scope regardless of the assignment target.
    pub fn set_own(&mut self, name: &str, value: Value) {
        if !self.has_counters && name.starts_with(INCDEC_PREFIX) {
            self.has_counters = true;
        }
        let cur = self.current;
        self.frame_mut(cur).insert(name, value);
    }

    /// Gets a value defined directly on the current scope (not parent scopes).
    pub fn get_own(&self, name: &str) -> Option<Value> {
        self.frame(self.current).get(name).cloned()
    }

    /// Returns all `(name, Value)` pairs defined directly on the current scope.
    pub fn own_values(&self) -> Vec<(String, Value)> {
        self.frame(self.current)
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }

    /// Initializes an inline slot on a freshly entered scope frame.
    #[inline]
    pub(crate) fn init_current_slot(&mut self, key: FrameKey, value: Value) -> usize {
        let cur = self.current;
        self.frame_mut(cur).push_inline_slot(key, value)
    }

    /// Directly overwrites a pre-initialized inline slot on the current frame (O(1),
    /// no string comparison or allocation).
    #[inline]
    pub(crate) fn set_current_slot(&mut self, slot: usize, value: Value) {
        let cur = self.current;
        self.frame_mut(cur).inline_values[slot] = Some(value);
    }

    /// Updates a `ForLoopData` stored in `slot` of the current frame in place via
    /// `Arc::make_mut` (zero allocation when unaliased, copy-on-write if captured).
    #[inline]
    pub(crate) fn update_forloop_slot(&mut self, slot: usize, iteration: usize, count: usize) {
        let cur = self.current;
        if let Some(Value::ForLoop(arc)) = self.frame_mut(cur).inline_values[slot].as_mut() {
            let data = Arc::make_mut(arc);
            data.index = iteration + 1;
            data.index0 = iteration;
            data.rindex = count - iteration;
            data.rindex0 = count - iteration - 1;
            data.first = iteration == 0;
            data.last = iteration == count - 1;
        }
    }

    /// Records the next `offset: continue` cursor in the current assignment scope
    /// without allocating or touching `Frame` slots.
    #[inline]
    pub(crate) fn set_for_continue(&mut self, key: &Arc<str>, value: i64) {
        let target = self.frame(self.current).assignment;
        for i in 0..self.for_continue_inline_len {
            let (frame, ref existing, ref mut val) = self.for_continue_inline[i];
            if frame == target {
                if let Some(existing) = existing {
                    if Arc::ptr_eq(existing, key) || existing.as_ref().eq_ignore_ascii_case(key) {
                        *val = value;
                        return;
                    }
                }
            }
        }
        if self.for_continue_inline_len < self.for_continue_inline.len() {
            let idx = self.for_continue_inline_len;
            self.for_continue_inline[idx] = (target, Some(Arc::clone(key)), value);
            self.for_continue_inline_len = idx + 1;
            return;
        }
        for (frame, existing, val) in &mut self.for_continue_overflow {
            if *frame == target
                && (Arc::ptr_eq(existing, key) || existing.as_ref().eq_ignore_ascii_case(key))
            {
                *val = value;
                return;
            }
        }
        self.for_continue_overflow.push((target, Arc::clone(key), value));
    }

    /// Looks up the active `offset: continue` cursor along the scope chain.
    pub(crate) fn get_for_continue(&self, key: &str) -> i64 {
        if self.for_continue_inline_len == 0 {
            return 0;
        }
        let mut idx = self.current;
        loop {
            for i in 0..self.for_continue_inline_len {
                let (frame, ref existing, val) = self.for_continue_inline[i];
                if frame == idx {
                    if let Some(existing) = existing {
                        if existing.as_ref().eq_ignore_ascii_case(key) {
                            return val;
                        }
                    }
                }
            }
            for (frame, existing, val) in &self.for_continue_overflow {
                if *frame == idx && existing.as_ref().eq_ignore_ascii_case(key) {
                    return *val;
                }
            }
            let parent = self.frame(idx).parent;
            if parent == GLOBAL {
                break;
            }
            idx = parent;
        }
        0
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
                (self.current, self.frame(self.current).assignment)
            }
            ScopeBehavior::Isolated => (self.root, usize::MAX),
        };
        let index = self.frame_len;
        let assignment = if assignment == usize::MAX { index } else { assignment };
        self.push_frame(parent, assignment, previous);
        self.current = index;
        Ok(index)
    }

    pub fn exit_scope(&mut self, index: usize) {
        debug_assert_eq!(self.current, index);
        self.current = self.frame(index).previous;
        self.truncate_frames(index);
        self.recursion -= 1;
        if self.for_continue_inline_len > 0 {
            let mut write = 0;
            for read in 0..self.for_continue_inline_len {
                if self.for_continue_inline[read].0 < index {
                    if write != read {
                        self.for_continue_inline[write] =
                            std::mem::replace(&mut self.for_continue_inline[read], (0, None, 0));
                    }
                    write += 1;
                } else {
                    self.for_continue_inline[read] = (0, None, 0);
                }
            }
            self.for_continue_inline_len = write;
            if !self.for_continue_overflow.is_empty() {
                self.for_continue_overflow.retain(|(frame, _, _)| *frame < index);
            }
        }
    }

    /// Enters a `{% render %}` isolated scope: isolates variables to `root`, resets
    /// `cycle_counters`, `ifchanged_previous`, and `pending_interrupts`, and disables `include`.
    pub fn enter_render_tag_scope(&mut self) -> Result<RenderTagGuard> {
        let scope_index = self.enter_scope(ScopeBehavior::Isolated)?;
        let prev_in_render = std::mem::replace(&mut self.in_render_tag, true);
        let prev_cycle_counters = std::mem::take(&mut self.cycle_counters);
        let prev_ifchanged = self.ifchanged_previous.take();
        let prev_pending_interrupts = std::mem::take(&mut self.pending_interrupts);
        let prev_for_continue_inline =
            std::mem::replace(&mut self.for_continue_inline, [(0, None, 0), (0, None, 0)]);
        let prev_for_continue_inline_len =
            std::mem::replace(&mut self.for_continue_inline_len, 0);
        let prev_for_continue_overflow = std::mem::take(&mut self.for_continue_overflow);
        Ok(RenderTagGuard {
            scope_index,
            prev_in_render,
            prev_cycle_counters,
            prev_ifchanged,
            prev_pending_interrupts,
            prev_for_continue_inline,
            prev_for_continue_inline_len,
            prev_for_continue_overflow,
        })
    }

    pub fn exit_render_tag_scope(&mut self, guard: RenderTagGuard) {
        self.in_render_tag = guard.prev_in_render;
        self.cycle_counters = guard.prev_cycle_counters;
        self.ifchanged_previous = guard.prev_ifchanged;
        self.pending_interrupts = guard.prev_pending_interrupts;
        self.for_continue_inline = guard.prev_for_continue_inline;
        self.for_continue_inline_len = guard.prev_for_continue_inline_len;
        self.for_continue_overflow = guard.prev_for_continue_overflow;
        self.exit_scope(guard.scope_index);
    }

    /// Fluid v3 `TemplateContext.GetFrame(scope)`: returns the first scope under `root`
    /// belonging to the current template or `render` partial.
    pub fn get_frame_id(&self, mut scope_idx: usize) -> usize {
        while scope_idx != self.root {
            let parent = self.frame(scope_idx).parent;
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
        let mut idx = self.frame(self.current).previous;
        loop {
            if idx < self.frame_len && self.get_frame_id(idx) == frame_id {
                return idx;
            }
            if idx == 0 || idx >= self.frame_len {
                break;
            }
            let prev = self.frame(idx).previous;
            if prev == idx {
                break;
            }
            idx = prev;
        }
        if frame_id < self.frame_len {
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
            if self.frame(idx).contains_key(name) {
                return value;
            }
            idx = self.frame(idx).parent;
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
