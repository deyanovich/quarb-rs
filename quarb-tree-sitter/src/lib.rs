//! Tree-sitter syntax-level adapter for the Quarb query engine.
//!
//! The trait is named `ArborAdapter`; this adapter takes the name
//! literally: a source file parses (tree-sitter) into its syntax
//! tree, and the tree is the arbor. Node kinds are the edge names
//! (`//function_item`, `//call_expression`), a node's value
//! (`::`) is its source text, and tree-sitter's *fields* become
//! properties — `::name` on a `function_item` is the function's
//! name, `::body` its block — so
//! `//function_item[::name = "main"]` reads as it should.
//!
//! Only *named* nodes appear (punctuation and keywords are
//! syntax, not structure). Metadata: `:::kind`, `:::field` (this
//! node's field name in its parent), `:::start-line` /
//! `:::end-line` (1-based); the number of a node's children is
//! the core `:n-children`. Rust, Python, JavaScript, and C, by
//! extension (`rs`, `py`, `js`, `mjs`, `cjs`, `jsx`, `c`, `h`); the
//! grammar set is compile-time and easily grown.
//!
//! This literal reading is *the syntax level* — the default for
//! source files. The `quarb-code` crate derives *the code level*
//! from this same parse: declared identifiers as node names.
//!
//! Composed (`qua --graft`), source files graft like JSON does
//! — `//function_item::name` over a whole directory tree is one
//! query across every parsed file.

use quarb::{ArborAdapter, NodeId, Value};

mod ast_cache;
pub use ast_cache::Cache;

thread_local! {
    /// The AST cache for this thread, or `None` (uncached). Set once
    /// by the CLI from `--cache`; consulted by every `parse` call, so
    /// single-file and `--graft` (via quarb-compose) both benefit.
    static CACHE: std::cell::RefCell<Option<Cache>> = const { std::cell::RefCell::new(None) };
}

/// Enable or disable the persistent AST cache for this thread.
pub fn set_cache(cache: Option<Cache>) {
    CACHE.with(|c| *c.borrow_mut() = cache);
}

/// An error parsing a source file.
#[derive(Debug, thiserror::Error)]
pub enum TreeSitterError {
    #[error("tree-sitter: {0}")]
    Io(#[from] std::io::Error),
    #[error("tree-sitter: no grammar for extension {0:?}")]
    Language(String),
    #[error("tree-sitter: {0}")]
    Encoding(String),
    #[error("tree-sitter: parse produced no tree")]
    Parse,
}

/// One interned syntax node. Public so a higher level (the
/// `quarb-code` code level) can lower the parse without
/// re-parsing — and without paying the cache twice. Invariants:
/// the vector is pre-order (a parent precedes its children),
/// `NodeId(0)` is the root, and only tree-sitter's *named* nodes
/// appear.
#[derive(Debug, PartialEq)]
pub struct Node {
    pub kind: &'static str,
    /// This node's field name in its parent, if any.
    pub field: Option<&'static str>,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    /// Byte range into the source.
    pub start: usize,
    pub end: usize,
    /// 1-based lines.
    pub start_line: usize,
    pub end_line: usize,
    /// Field name → child index, for `::field` properties.
    pub fields: Vec<(&'static str, usize)>,
}

/// A parsed source file, exposed as its syntax tree.
pub struct TreeSitterAdapter {
    source: String,
    nodes: Vec<Node>,
    /// The ordinals of the siblings whose names repeat, as the
    /// node's path writes them, listed once a parent however many
    /// of its children are printed ([`quarb::SiblingOrdinals`]).
    ordinals: quarb::SiblingOrdinals,
}

/// Every extension that has a grammar, the arms of [`language`]: the
/// source languages' words in the notations' vocabulary (`<rs>` at a
/// step, `?format=py`). The model's parser holds the same words,
/// under which no model declares a trait, and a test of `qua` holds
/// the two lists together: a language added here is added there.
pub const EXTENSIONS: &[&str] = &["rs", "py", "js", "mjs", "cjs", "jsx", "c", "h"];

/// A language's long name beside the word of [`EXTENSIONS`] it is a
/// synonym of wherever a notation is named as an operand or an
/// option (`graft(rust)`, `?format=python`, `--format javascript`;
/// the user's ruling of 2026-11-29). C's name is its word. They are
/// the names the code level's `:::lang` answers and the traits the
/// filesystem gives a source file by its extension.
pub const LONG_NAMES: &[(&str, &str)] = &[("rust", "rs"), ("python", "py"), ("javascript", "js")];

/// The word a long name is a synonym of; any other text as it is.
pub fn extension_of(word: &str) -> &str {
    LONG_NAMES
        .iter()
        .find(|(long, _)| *long == word)
        .map_or(word, |(_, ext)| ext)
}

/// The grammar for a file extension.
fn language(ext: &str) -> Option<tree_sitter::Language> {
    match ext {
        "rs" => Some(tree_sitter_rust::LANGUAGE.into()),
        "py" => Some(tree_sitter_python::LANGUAGE.into()),
        "js" | "mjs" | "cjs" | "jsx" => Some(tree_sitter_javascript::LANGUAGE.into()),
        "c" | "h" => Some(tree_sitter_c::LANGUAGE.into()),
        _ => None,
    }
}

/// Whether an extension has a grammar (for dispatch and grafting).
pub fn supported(ext: &str) -> bool {
    language(ext).is_some()
}

impl TreeSitterAdapter {
    /// Parse source text as `ext`'s language. When the thread's AST
    /// cache is enabled (see [`set_cache`]), a cache hit for this
    /// exact content skips tree-sitter entirely; a miss parses and
    /// stores. Caching is transparent — the returned adapter is
    /// identical either way.
    pub fn parse(text: &str, ext: &str) -> Result<Self, TreeSitterError> {
        if let Some(cache) = CACHE.with(|c| c.borrow().clone())
            && let Some(lang) = language(ext)
        {
            let tag = ast_cache::lang_tag(ext);
            if tag != 0 {
                let hash = quarb::sha256(text.as_bytes());
                if let Some(nodes) = ast_cache::load(&cache, tag, &lang, &hash, text) {
                    return Ok(TreeSitterAdapter {
                        ordinals: Default::default(),
                        source: text.to_string(),
                        nodes,
                    });
                }
                let adapter = Self::parse_raw(text, ext)?;
                ast_cache::store(&cache, &adapter.nodes, tag, &lang, &hash, text.len() as u64);
                return Ok(adapter);
            }
        }
        Self::parse_raw(text, ext)
    }

    /// Parse without consulting the cache — the direct tree-sitter
    /// path, and the miss path of [`parse`].
    fn parse_raw(text: &str, ext: &str) -> Result<Self, TreeSitterError> {
        let lang = language(ext).ok_or_else(|| TreeSitterError::Language(ext.to_string()))?;
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&lang)
            .map_err(|_| TreeSitterError::Language(ext.to_string()))?;
        let tree = parser.parse(text, None).ok_or(TreeSitterError::Parse)?;
        let mut nodes = Vec::new();
        build(&mut nodes, tree.root_node());
        Ok(TreeSitterAdapter {
            ordinals: Default::default(),
            source: text.to_string(),
            nodes,
        })
    }

    /// Parse a file, language by extension.
    pub fn open(path: &std::path::Path) -> Result<Self, TreeSitterError> {
        Self::open_with_decoding(path, &quarb::source::SourceDecoding::default())
    }

    /// [`open`](Self::open) under a mount's source-boundary rule:
    /// the file decodes by `?encoding=`, a byte-order mark, else
    /// strict UTF-8 — refused with the byte offset otherwise.
    pub fn open_with_decoding(
        path: &std::path::Path,
        decoding: &quarb::source::SourceDecoding,
    ) -> Result<Self, TreeSitterError> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let bytes = std::fs::read(path)?;
        let name = path.display().to_string();
        let text = decoding
            .decode(&name, &bytes)
            .map_err(|e| TreeSitterError::Encoding(format!("{name}: {e}")))?
            .text;
        Self::parse(&text, &ext)
    }

    /// A human-readable locator: the node's path as every mount
    /// prints one, a step a node, with its ordinal among the siblings
    /// of its kind where the kind repeats,
    /// `/line_comment[1]/doc_comment` (the user's ruling of
    /// 2026-12-07, AS113). It is the path the node's provenance
    /// answers, and it reads as a query. The line a node starts at is
    /// read at `:::start-line`. Until 0.78 the locator was a chain of
    /// `kind:start-line`, a notation of this adapter alone, which no
    /// query reads.
    pub fn locator(&self, node: NodeId) -> String {
        quarb::locator_path_held(self, node, &self.ordinals)
    }

    fn text_of(&self, n: &Node) -> &str {
        &self.source[n.start.min(self.source.len())..n.end.min(self.source.len())]
    }

    /// The interned nodes, pre-order; `NodeId(0)` is the root.
    /// The seam the code level lowers from.
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// The parsed source text.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// A node's source text.
    pub fn text(&self, node: NodeId) -> &str {
        self.text_of(&self.nodes[node.0 as usize])
    }
}

/// Intern the named nodes. Uses an explicit stack rather than
/// recursion so a deeply nested source file (thousands of levels)
/// can't overflow the call stack. Nodes are interned in the same
/// pre-order the recursive walk produced.
fn build(nodes: &mut Vec<Node>, root: tree_sitter::Node<'_>) {
    // (tree-sitter node, parent id, this node's field in its parent)
    let mut stack: Vec<(tree_sitter::Node<'_>, Option<NodeId>, Option<&'static str>)> =
        vec![(root, None, None)];
    while let Some((ts, parent, field)) = stack.pop() {
        let id = NodeId(nodes.len() as u64);
        nodes.push(Node {
            kind: ts.kind(),
            field,
            parent,
            children: Vec::new(),
            start: ts.start_byte(),
            end: ts.end_byte(),
            start_line: ts.start_position().row + 1,
            end_line: ts.end_position().row + 1,
            fields: Vec::new(),
        });
        // Record this node with its parent, preserving child order
        // and the field-name → child-index map.
        if let Some(p) = parent {
            let pnode = &mut nodes[p.0 as usize];
            if let Some(f) = field {
                pnode.fields.push((f, pnode.children.len()));
            }
            pnode.children.push(id);
        }
        // Collect named children, then push them reversed so they
        // pop — and get interned — in source order (a pre-order DFS,
        // matching the previous recursive numbering).
        let mut cursor = ts.walk();
        let mut kids = Vec::new();
        if cursor.goto_first_child() {
            loop {
                let child = cursor.node();
                if child.is_named() {
                    kids.push((child, cursor.field_name()));
                }
                if !cursor.goto_next_sibling() {
                    break;
                }
            }
        }
        for (child, f) in kids.into_iter().rev() {
            stack.push((child, Some(id), f));
        }
    }
}

impl ArborAdapter for TreeSitterAdapter {
    /// This source defines no references to resolve.
    fn resolves_references(&self) -> bool {
        false
    }

    fn root(&self) -> NodeId {
        NodeId(0)
    }

    /// In memory: an unscoped reverse resolution or value match may
    /// walk the arbor.
    fn walks_for_references(&self) -> bool {
        true
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.nodes[node.0 as usize].children.clone()
    }

    /// The node kind (`function_item`, `identifier`, ...); the
    /// root (source_file/module/program) stays unnamed so `/`
    /// starts at its children.
    fn name(&self, node: NodeId) -> Option<String> {
        let n = &self.nodes[node.0 as usize];
        n.parent.map(|_| n.kind.to_string())
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.nodes[node.0 as usize].parent
    }

    /// The kind, as a trait too (`<function_item>` where a trait
    /// filter reads better than a name step).
    fn traits(&self, node: NodeId) -> Vec<String> {
        vec![self.nodes[node.0 as usize].kind.to_string()]
    }

    /// Tree-sitter fields: `::name` on a function is the name
    /// child's source text.
    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        let n = &self.nodes[node.0 as usize];
        let (_, idx) = n.fields.iter().find(|(f, _)| *f == name)?;
        let child = &self.nodes[n.children[*idx].0 as usize];
        Some(Value::Str(self.text_of(child).to_string()))
    }

    /// The names `:props` lists and `| %` reads: the fields the
    /// grammar declares on this node, each once, in the order of the
    /// source. A child is named by its kind, which is no property
    /// (the trait's default listed the children's kinds and none of
    /// the fields, so a function's `:props` named `identifier` where
    /// `::name` answered).
    fn property_names(&self, node: NodeId) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for (field, _) in &self.nodes[node.0 as usize].fields {
            if !names.iter().any(|n| n == field) {
                names.push(field.to_string());
            }
        }
        names
    }

    /// A node's source text.
    fn default_value(&self, node: NodeId) -> Option<Value> {
        Some(Value::Str(
            self.text_of(&self.nodes[node.0 as usize]).to_string(),
        ))
    }

    /// The `:::` keys this adapter answers (`:meta` lists the ones

    /// a node answers).

    fn metadata_catalogue(&self) -> &'static [&'static str] {
        &["kind", "field", "start-line", "end-line"]
    }

    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        let n = &self.nodes[node.0 as usize];
        match key {
            "kind" => Some(Value::Str(n.kind.to_string())),
            "field" => n.field.map(|f| Value::Str(f.to_string())),
            "start-line" => Some(Value::Int(n.start_line as i64)),
            "end-line" => Some(Value::Int(n.end_line as i64)),
            _ => None,
        }
    }
}
