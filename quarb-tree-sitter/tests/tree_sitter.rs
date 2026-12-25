use quarb_tree_sitter::TreeSitterAdapter;

#[test]
fn rust_functions_fields_and_lines() {
    let src = "fn main() { greet(\"hi\"); }\nfn greet(s: &str) {}\n";
    let a = TreeSitterAdapter::parse(src, "rs").unwrap();
    let v = |q: &str| match quarb::run(q, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
    };
    assert_eq!(v("//function_item::name"), ["main", "greet"]);
    assert_eq!(v("//function_item[::name = \"greet\"]:::start-line"), ["2"]);
    assert_eq!(v("//call_expression::function"), ["greet"]);
    assert_eq!(v("//string_literal:: @| count"), ["1"]);
    assert_eq!(v("/function_item[1]::name"), ["main"]);
}

#[test]
fn python_and_unknown_ext() {
    let a = TreeSitterAdapter::parse("def f():\n    return 1\n", "py").unwrap();
    match quarb::run("//function_definition::name", &a).unwrap() {
        quarb::QueryResult::Values(vs) => assert_eq!(vs[0].to_string(), "f"),
        _ => panic!(),
    }
    assert!(TreeSitterAdapter::parse("x", "zig").is_err());
}

#[test]
fn deeply_nested_does_not_overflow() {
    use quarb::ArborAdapter;
    // Thousands of nesting levels: interning the tree by recursion
    // would overflow the call stack. The iterative walk handles it,
    // and tree-sitter parses the nesting itself. `[[[…]]]` is a valid
    // JS array nested `depth` deep.
    let depth = 20_000;
    let src = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
    let a = TreeSitterAdapter::parse(&src, "js").unwrap();
    // Parsing returned (no stack overflow) and the tree is well-formed:
    // the top-level expression is the single named child of the root.
    // (Checked shallowly, so the test exercises `build`, not a deep
    // engine traversal.)
    assert_eq!(a.children(a.root()).len(), 1);
}

#[test]
fn c_grammar() {
    let src = r#"
static int helper(int a, int b) { return a + b; }
int main(void) {
    for (int i = 0; i < 3; i++) {
        helper(i, 1);
    }
    return 0;
}
"#;
    let a = quarb_tree_sitter::TreeSitterAdapter::parse(src, "c").unwrap();
    let got = quarb::run("//function_definition::declarator", &a).unwrap();
    match got {
        quarb::QueryResult::Values(vs) => {
            let names: Vec<String> = vs.iter().map(|v| v.to_string()).collect();
            assert_eq!(names, ["helper(int a, int b)", "main(void)"]);
        }
        _ => panic!("expected values"),
    }
    let got = quarb::run("//for_statement//call_expression", &a).unwrap();
    match got {
        quarb::QueryResult::Nodes(ns) => assert_eq!(ns.len(), 1),
        _ => panic!("expected nodes"),
    }
    assert!(quarb_tree_sitter::supported("c"));
    assert!(quarb_tree_sitter::supported("h"));
}

/// Finding 22: a source file decodes under the mount's rule
/// (`?encoding=`, a byte-order mark, else strict UTF-8), refused
/// with the byte offset otherwise — never read with replacement
/// characters.
#[test]
fn a_source_file_decodes_under_the_mounts_rule() {
    let dir = std::env::temp_dir().join(format!("quarb-ts-enc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("ru.py");
    // s = "Привет" in windows-1251.
    std::fs::write(&p, b"s = \"\xcf\xf0\xe8\xe2\xe5\xf2\"\n").unwrap();
    let err = match TreeSitterAdapter::open(&p) {
        Err(e) => e.to_string(),
        Ok(_) => panic!("decoded where a refusal was due"),
    };
    assert!(err.contains("?encoding="), "{err}");
    let d = quarb::source::SourceDecoding::default()
        .with_option(Some("windows-1251"))
        .unwrap();
    let a = TreeSitterAdapter::open_with_decoding(&p, &d).unwrap();
    assert!(a.source().contains("Привет"));
}

/// `:props` lists the fields the grammar declares on a node, and
/// `| %` is the record of them. A child's kind is no property. The
/// listing named the kinds (`identifier`, `parameters`, `block`).
#[test]
fn a_node_lists_its_fields_as_its_properties() {
    let src = "fn main() { greet(\"hi\"); }\nfn greet(s: &str) {}\n";
    let a = TreeSitterAdapter::parse(src, "rs").unwrap();
    let v = |q: &str| match quarb::run(q, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
    };
    // (a node's text is its default projection, the property with the
    // empty name, first among the names and in the record: the user's
    // ruling of 2026-12-22 on the digests, AT3; until 0.80 neither
    // held it)
    assert_eq!(v("/function_item[2]:props"), [", name, parameters, body"]);
    assert_eq!(
        v("/function_item[2] | %"),
        [
            r#"%("" = "fn greet(s: &str) {}"; name = "greet"; parameters = "(s: &str)"; body = "{}")"#
        ]
    );
    assert_eq!(
        v("//call_expression | %"),
        [r#"%("" = "greet(\"hi\")"; function = "greet"; arguments = "(\"hi\")")"#]
    );
}
