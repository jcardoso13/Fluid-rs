//! `TemplateOptions` (application-wide configuration) and `TemplateContext`
//! (per-render state: the scope chain, counters and ambient values).

use crate::error::{LiquidError, Result, MAX_RECURSION_MESSAGE};
use crate::value::{Dict, Value};
use std::collections::HashMap;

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

/// Loads external templates for `{% include %}` / `{% render %}`.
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
    /// Maximum statements/loop iterations. Default 0 (unlimited).
    pub max_steps: usize,
    /// Maximum output size in characters. Default 0 (unlimited).
    pub max_output_size: usize,
    /// Maximum materialized collection size. Default 0 (unlimited).
    pub max_collection_size: usize,
    /// Whitespace trimming beyond the explicit `{%-`/`-%}` markers.
    pub trimming: TrimmingFlags,
    /// When false (default) whitespace control stops at the first newline.
    pub greedy: bool,
    /// Values visible to every render (the `TemplateOptions.GlobalValues` scope).
    pub global_values: Dict,
    /// Enables `{% liquid %}`-style inline tags (`FluidParserOptions.AllowLiquidTag`).
    pub allow_liquid_tag: bool,
    /// Enables parenthesized expressions (`FluidParserOptions.AllowParentheses`).
    pub allow_parentheses: bool,
    /// `TemplateOptions.JavaScriptEncoder = UnsafeRelaxedJsonEscaping`:
    /// the `json` family of filters escapes only `"`, `\` and control
    /// characters instead of HTML-sensitive and non-ASCII ones.
    pub relaxed_json_escaping: bool,
    pub loader: Option<Box<dyn TemplateLoader>>,
    pub filters: crate::filters::FilterRegistry,
}

impl Default for TemplateOptions {
    fn default() -> Self {
        TemplateOptions {
            strict_variables: false,
            strict_filters: false,
            max_recursion: 100,
            max_steps: 0,
            max_output_size: 0,
            max_collection_size: 0,
            trimming: TrimmingFlags::default(),
            greedy: true,
            global_values: Dict::new(),
            allow_liquid_tag: false,
            allow_parentheses: false,
            relaxed_json_escaping: false,
            loader: None,
            filters: crate::filters::FilterRegistry::with_standard_filters(),
        }
    }
}

struct Frame {
    values: HashMap<String, Value>,
    parent: usize,
    assignment: usize,
    /// The scope that was current when this frame was entered (restored on exit).
    previous: usize,
}

const GLOBAL: usize = usize::MAX;

pub struct TemplateContext<'a> {
    pub options: &'a TemplateOptions,
    frames: Vec<Frame>,
    current: usize,
    root: usize,
    global: Dict,
    recursion: usize,
    steps: usize,
    /// `cycle` counters, keyed like `CycleStatement`'s register keys.
    pub cycle_counters: HashMap<String, usize>,
    /// The last `{% ifchanged %}` output (shared across all ifchanged blocks).
    pub ifchanged_previous: Option<String>,
    /// Parsed templates loaded by `include`/`render`.
    pub(crate) loaded: std::cell::RefCell<HashMap<String, LoadedTemplate>>,
}

/// A parsed template cached for `include`/`render`, with its resolved path.
#[derive(Clone)]
pub struct LoadedTemplate(pub std::sync::Arc<crate::template::Template>, pub String);

impl<'a> TemplateContext<'a> {
    pub fn new(options: &'a TemplateOptions) -> Self {
        let root = Frame {
            values: HashMap::new(),
            parent: GLOBAL,
            assignment: 0,
            previous: 0,
        };
        TemplateContext {
            options,
            frames: vec![root],
            current: 0,
            root: 0,
            global: options.global_values.clone(),
            recursion: 0,
            steps: 0,
            cycle_counters: HashMap::new(),
            ifchanged_previous: None,
            loaded: std::cell::RefCell::new(HashMap::new()),
        }
    }

    /// Walks the scope chain; returns `Undefined` when the name is unknown.
    pub fn get(&self, name: &str) -> Value {
        let mut idx = self.current;
        loop {
            let frame = &self.frames[idx];
            if let Some(v) = frame.values.get(&name.to_lowercase()) {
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

    /// Assigns to the current assignment target (see `ScopeBehavior`).
    pub fn set(&mut self, name: &str, value: Value) {
        let target = self.frames[self.current].assignment;
        self.frames[target].values.insert(name.to_lowercase(), value);
    }

    /// Assigns into the current scope regardless of the assignment target.
    pub fn set_own(&mut self, name: &str, value: Value) {
        self.frames[self.current].values.insert(name.to_lowercase(), value);
    }

    pub fn enter_scope(&mut self, behavior: ScopeBehavior) -> Result<usize> {
        if self.options.max_recursion > 0 && self.recursion >= self.options.max_recursion {
            return Err(LiquidError::limit(MAX_RECURSION_MESSAGE));
        }
        self.recursion += 1;
        let previous = self.current;
        let (parent, assignment) = match behavior {
            ScopeBehavior::Local => (self.current, usize::MAX), // self, resolved below
            ScopeBehavior::WriteThrough => {
                (self.current, self.frames[self.current].assignment)
            }
            ScopeBehavior::Isolated => (self.root, usize::MAX), // self, resolved below
        };
        let index = self.frames.len();
        let assignment = if assignment == usize::MAX { index } else { assignment };
        self.frames.push(Frame {
            values: HashMap::new(),
            parent,
            assignment,
            previous,
        });
        self.current = index;
        Ok(index)
    }

    pub fn exit_scope(&mut self, index: usize) {
        debug_assert_eq!(self.current, index);
        self.current = self.frames[index].previous;
        self.frames.truncate(index);
        self.recursion -= 1;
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

    /// The `$$incdec$$$` shadow namespace used by `increment`/`decrement`.
    pub fn incdec_key(name: &str) -> String {
        format!("{}{}", INCDEC_PREFIX, name)
    }

    /// Resolves an identifier: the scope chain first, then the
    /// `increment`/`decrement` shadow namespace.
    pub fn get_identifier(&self, name: &str) -> Value {
        let value = self.get(name);
        if value.is_undefined() {
            let shadow = self.get(&Self::incdec_key(name));
            if !shadow.is_undefined() {
                return shadow;
            }
        }
        value
    }
}

pub const INCDEC_PREFIX: &str = "$$incdec$$$";
