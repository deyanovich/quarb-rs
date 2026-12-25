//! The object graph over a hand-assembled PDF: objects named by
//! their declared /Type, references as edges (->Root, ->Kids,
//! and <-Parent finding the children), scalars as properties.

use quarb::QueryResult;
use quarb_pdf::PdfAdapter;

fn pdf(objects: &[&str]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).into_bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n", objects.len() + 1).into_bytes());
    out.extend(b"0000000000 65535 f \n");
    for off in offsets {
        out.extend(format!("{off:010} 00000 n \n").into_bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF",
            objects.len() + 1
        )
        .into_bytes(),
    );
    out
}

fn doc() -> PdfAdapter {
    PdfAdapter::load(&pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
        "<< /Type /Page /Parent 2 0 R /Rotate 90 >>",
    ]))
    .unwrap()
}

fn values(a: &PdfAdapter, q: &str) -> Vec<String> {
    match quarb::run(q, a).unwrap() {
        QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| a.locator(*n)).collect(),
    }
}

#[test]
fn objects_by_declared_type() {
    let a = doc();
    assert_eq!(values(&a, "/objects/page @| count"), ["2"]);
    assert_eq!(values(&a, "/objects/catalog::id"), ["1 0"]);
    assert_eq!(values(&a, "/objects/pages/Count::"), Vec::<String>::new());
    // scalar dict entries are properties
    assert_eq!(values(&a, "/objects/pages::Count"), ["2"]);
    assert_eq!(values(&a, "/objects/page[::Rotate = 90]::id"), ["4 0"]);
}

#[test]
fn references_are_edges() {
    let a = doc();
    // the trailer points at the catalog; Kids fan out as items
    assert_eq!(values(&a, "/trailer->Root::id"), ["1 0"]);
    assert_eq!(values(&a, "/objects/pages->Kids @| count"), ["2"]);
    // the reverse fabric: which objects point at the pages node
    // through their Parent key — the children pages
    assert_eq!(values(&a, "/objects/pages<-Parent @| count"), ["2"]);
    // walk: catalog -> Pages -> items -> back up by Parent
    assert_eq!(
        values(
            &a,
            "/objects/catalog->Pages->Kids[::Rotate = 90]->Parent::id"
        ),
        ["2 0"]
    );
}

#[test]
fn direct_structure_is_children() {
    let a = doc();
    // MediaBox is a direct array: a child named by its key, its
    // scalar elements as items
    assert_eq!(
        values(&a, "/objects/page/MediaBox/item::"),
        ["0", "0", "612", "792"]
    );
}

#[test]
fn not_a_pdf_refuses() {
    assert!(PdfAdapter::load(b"nope").is_err());
}

/// `:props` lists the scalar entries a `::name` answers, and `| %`
/// is the record of them (spec, Tables and Reshapes: "On a node,
/// `| %` is the record of its properties ... whose names `:props`
/// lists"). A dictionary or an array written in place is a child
/// and no property. The listing named `MediaBox` and nothing else.
#[test]
fn an_object_lists_the_properties_it_answers() {
    let a = doc();
    assert_eq!(values(&a, "/objects/page[1]:props"), ["id, Type"]);
    assert_eq!(
        values(&a, "/objects/page[2] | %"),
        [r#"%(id = "4 0"; Type = "Page"; Rotate = 90)"#]
    );
    assert_eq!(
        values(&a, "/objects/pages | %"),
        [r#"%(id = "2 0"; Type = "Pages"; Count = 2)"#]
    );
    // a child that holds a container is no field of the record
    assert_eq!(values(&a, "/objects/page[1]/MediaBox @| count"), ["1"]);
}

/// A dictionary that declares no type the reader knows carries no
/// trait, an object's own and one written in place alike: it is a
/// node and nothing more, its kind reads `node`, a word that is no
/// trait, and `<!*>` selects it (the user's ruling of 2026-12-22:
/// "No trait for this container in the four formats (JSON, YAML,
/// TOML, CBOR, both readings), and in the Firebase, Kubernetes and
/// PDF readers alike"). It carried `dictionary` until 0.80: `:kind`
/// answered "dictionary", `<dictionary>` selected it and `<!*>`
/// selected nothing. An object of a declared type keeps its kind, as
/// the trailer, a stream, a list and a scalar do.
#[test]
fn a_dictionary_carries_no_trait() {
    let a = PdfAdapter::load(&pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /Resources << /ProcSet [/PDF /Text] >> \
         /Annots [<< /Subtype /Link >>] >>",
        // a dictionary of no type, and one of a type the reader does
        // not know
        "<< /Producer (Herodotus) >>",
        "<< /Type /Histories /Book 1 >>",
        "<< /Length 3 >>\nstream\nabc\nendstream",
        "[1 (Iliad)]",
        "42",
    ]))
    .unwrap();
    assert_eq!(
        values(&a, "/objects/* | %(::id; :name; :kind; :traits)"),
        [
            r#"%(id = "1 0"; name = "catalog"; kind = "catalog"; traits = @("catalog"))"#,
            r#"%(id = "2 0"; name = "pages"; kind = "pages"; traits = @("pages"))"#,
            r#"%(id = "3 0"; name = "page"; kind = "page"; traits = @("page"))"#,
            r#"%(id = "4 0"; name = "object"; kind = "node"; traits = @())"#,
            r#"%(id = "5 0"; name = "histories"; kind = "node"; traits = @())"#,
            r#"%(id = "6 0"; name = "object"; kind = "stream"; traits = @("stream"))"#,
            r#"%(id = "7 0"; name = "object"; kind = "list"; traits = @("list"))"#,
            r#"%(id = "8 0"; name = "object"; kind = "number"; traits = @("number"))"#,
        ]
    );
    // the two objects, and a dictionary written in place under a key
    // and in an array
    assert_eq!(
        values(&a, "//*<!*>"),
        [
            "/objects/page/Resources",
            "/objects/page/Annots/item",
            "/objects/object[1]",
            "/objects/histories"
        ]
    );
    assert_eq!(values(&a, "//*<!*> | :kind @| unique"), ["node"]);
    assert_eq!(values(&a, "/* | :kind"), ["trailer", "section"]);
    assert_eq!(values(&a, "^ | :kind"), ["document"]);
    assert_eq!(
        values(&a, "/objects/page/* | %(:name; :kind)"),
        [
            r#"%(name = "Resources"; kind = "node")"#,
            r#"%(name = "Annots"; kind = "list")"#
        ]
    );
    // the old word and the kind's word are no traits
    assert_eq!(values(&a, "//*<dictionary> @| count"), ["0"]);
    assert_eq!(values(&a, "//*<node> @| count"), ["0"]);
}
