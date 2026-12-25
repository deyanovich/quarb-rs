//! The reflection vocabulary lock (v5; every kind carries `form`,
//! its canonical text, from draft 204).
//!
//! A corpus spanning the whole syntax surface is reflected, and the
//! resulting inventory — every node kind with its property keys —
//! plus the spelling sets (axes, operators, matcher kinds, ...) must
//! match the locked vocabulary exactly. New syntax that grows the
//! vocabulary must extend both this test and the spec's normative
//! table in the same change; anything else failing here is an
//! accidental compatibility break.

use quarb::reflect::QueryArbor;
use quarb::{ArborAdapter, Value};
use std::collections::BTreeSet;

/// Every construct the reflector can emit, at least once.
const CORPUS: &[&str] = &[
    // the dereferenced projection in a value's brackets (2026-11-24)
    "/a/* | ::tags[&::n + 1]",
    // the three ordinals (2026-11-23): the thread's, the one among
    // the threads parentheses have in flight, and the one within a
    // condition in brackets
    "/a/*[$ord = 2] | (/b/* | %(t = $THREAD; g = $thread))",
    // the two counts (2026-12-01): of the query's context, and of
    // the threads parentheses have in flight
    "/a/* | (/b/* | %(n = $NTHREADS; g = $nthreads))",
    // a quantifier's facts by their own words, the list of totals,
    // the global step count and the monus (2026-11-21)
    "/a((->e){2}[$iter2 > 0]){1;3}[$iter > 1] | %(i = $iter; s = $steps -. 1; t = $total; c = @total; g = $STEPS)",
    // stacked braces and a cost function: a count, then a budget
    // under `abs` with the distal reach
    "/a(->e){1;3}{abs:;300_km}!",
    // a quarq template with an expansion (design paper: the quasiquote)
    "/row | .t(q(| %(${/cols/*}))) | %.",
    // descendant axis, traits, expr/index/range predicates,
    // adapter-metadata projection
    "//book<block || inline>[::pages > 200][2][1..3]:::ident",
    // the trait boolean algebra: &&, tight !, parens (CNF inside)
    "//sec<(a || b) && !deprecated>",
    // union branches, scalar + aggregate commands, literal args
    "/a || /b::x | upper @| join(\", \")",
    // the axis zoo (child, both reaches each way, siblings — one
    // step and the reach family — links)
    "/a//b//?c//!d\\e\\\\f\\\\?g\\\\!h>i<j->k<-l--m/*",
    "/a>>b>>?c>>!d<<e<<?f<<!g",
    // glob and regex matchers
    "/src/*.rs//(/^ch[0-9]+$/)",
    // resolution axes: with a reference label, and reverse without;
    // the reverse arrow's scope and label, the value match's target
    "/loan::book-->shelf/page<--(::id)",
    "/page<--cite(/a/*::id)",
    "/n::a=>(/s/*::b)",
    // core metadata, and/or/not, a bare truthy operand
    "/x[:index = 2 && !(::a = 1 || ::b)]",
    // comparison zoo
    "/x[::a != 1][::b < 2][::c <= 3][::d >= 4][::e *= \"q\"][::f !== (/z/)]",
    // literal types
    "/x[::a = true][::b = null][::c = 1.5]",
    // arithmetic zoo, parenthesized value group, unary minus
    "/x | ::a - ::b | ::c div ::d | ::e idiv ::f | (:index + 1) * 3",
    "/x[- :index = -2]",
    // pushes (named + bare), computed columns (named + bare),
    // register recalls, topic, ordinal filter, selection by ordinal
    "/x | .n(::a * ::b) | $.n | .named | . | .(::a + 1) \
     | [$THREAD mod 2 = 1] @| [2..-1] @| [3]",
    "/x | .(1) | .(2) | $_ | @. | %. | %.* | $. | $.2",
    // v2 additive growth (2026-10-20, draft 163): the capsa counted
    // back on both faces, the cursor record, the context table, a
    // signed quantity literal
    "/x | .a(1) | .b(2) | $.-2 | $.. | (.-2) | (..) | _ | _:topic | _:position::k | #_ | (-1_km + 1_km)",
    "/x/* | .M | .N | ((.-2))/y | ((..)) | %(a = $$..::k; b = $$.-2::k) | #. | ##. | #.:M",
    // the node side of the capsa: marks as references, the node
    // views, the position as a value (`$$_`) and its tail
    "/x/* | .M | @@. | %%. | %%.* | %(me = $$_; k = $$_::k; up = $$__::k)",
    "/row | [::n == (/(?<y>\\d+)/)] | %+ | .% | $.y",
    // subcontexts, named and bare
    "/users/* | .total(/orders/*/amt:: @| sum) | .(//y @| count)",
    // correlation (driver-first): the ON clause references the
    // driver as `$$0::…`, earlier entries as `$$k`, the candidate
    // itself bare or as `$$_`; a second entry exercises the
    // indexed ref
    "//user <=> //order[::uid = $$0::id && ::amt > $$_::limit] <=> //note[::oid = $$1::id]",
    // match captures
    "/row | [::name == (/^(\\w+), (\\w+)/)] | %(k = $1; j = $2)",
    // the windowed push's spans: closed, open-start, open-end, a
    // single offset; under a selector
    "/row | ::fare | .k(::class) | .m@{.k}[-2..0](mean) | $.m",
    "/row | ::fare | .s@[..0](sum) | .x@[0..](max) | .p@[-1]($_)",
    // fragments reflect expanded
    "def &adults: /row[::age >= 18]; &adults @| count",
    // interpolated strings: text segments and holes
    "/row | \"${::name} is ${::age}\"",
    // the root anchor, semantic in subcontext bodies
    "/row | .t(^/row @| count) | $.t",
    // the aggregate push, the aggregate record (enriched) and a
    // once-read register accessor after `@|`
    "/row | ::fare | .total@(count) @| %%(unique = unique @| count) @| $.total",
    // environment commands carry their alias as `lib`
    "/row | ::name | sh:tr(a-z; A-Z) @| go:sort(-r)",
    // a named option (the csv delimiter) reflects as an option node
    "/row | ::fare @| csv(\";\"; fare)",
    // outer-scope operands (correlated subqueries)
    "/row | .d(::dept) | .m(^/row[::dept = $.d][:index = $THREAD] | $$__::x | $$__/kid::y)",
    // path patterns: grouping, alternation, nesting, + quantifier
    "//div(/ul/li|/ol/li|/dl(/dt|/dd))+",
    // dot wildcard, {m,n}, proximal suffix; a group in a predicate
    // path; bare-operator sugar (reflects as a dot group)
    "/a(/.){2;3}?/b[(->ref)+]/{2}",
    // quantified crosslink, open max, distal suffix; tolerated form
    "//user(->manager_id){2;}! || //body/(p|div)",
    // the arrived-by edge: bare and projected, in edge-step predicates
    "/a->e[$-::qty > 1][$- = \"e\"]",
    // pattern pushes (breadcrumbs): expression and sub-query bodies,
    // bare and named — reflecting with the pipeline push kinds
    "/a(->e .($-::qty) .w(//x @| count))+ | @. | product",
    // group predicates: filtered before reach (targeted proximal)
    "/a(->e)+[::q > 1][$- = \"e\"]?",
    // the arrived-edges plural: bare and projected
    "/a->e | %(@-; @-::qty)",
    // the context operand and an inline pipe tail
    "/a | .p((::x div (@@_::x | sum) | round))",
    // the context family: the topics, the positions, the tables
    "/a/* | ::x | %(pct = $_ * 100 div sum(@_); who = @@_; n = (@_ | count))",
    "/a/* | .k(::x) | .v(::x * 2) | #.*:k | ##.* | (*_) | ((*_))::x",
    // the conditional, chained
    "/a | %(::n; bin = (::x < 2 ? \"lo\" : ::x < 9 ? \"mid\" : \"hi\"))",
    // the spread
    "/a->e | @-::roles | ... | ...",
    // the outer spread and the outer correlation (2026-07-11;
    // driver-first since 2026-07-25)
    "//order::amt <=>? //user[::id = $$0::uid] | ...?",
    // the every-witness correlation and its outer form (ruling 2026-11-11)
    "//user <=>* //order[::uid = $$0::id] <=>*? //note[::oid = $$1::id]",
    // the anchored operand (2026-07-11)
    "//commit[:::short = ^/tags/*:::short]",
    // marks and the (name) anchor (2026-07-11)
    "/movie .m <-ACTED_IN[::born > $$.m::released] | %(::name; $$.m::title)",
    // the branch-position mark anchor, inside a subcontext body
    "/movie .m /cast | .n($$.m/tags @| count) | %.",
    // the switch, equality and regex arms (2026-07-11)
    "/c/* | (::kind ?= \"a\" ? 1 : (/^b/) ? 2 : 0)",
    // the shell as an environment command (2026-11-02; the backtick and
    // sh(cmd) are retired; reflects as a cmd with its lib)
    "/files/* | sh:wc(-l)",
    // the value-side provenance projection (2026-09-06): `:key`
    // after a recall
    "/x | .v(::a) | $.v:%provenance:text",
    // the node read (2026-09-07; attached regulae 2026-10-31): the
    // attaching push, the read after a node path and alone, the
    // record of a node's attachments
    "//x | .:v(::a) | <-link:.v | :.v | (<-link:%.)",
    // the edge's ends as node operands (2026-10-31): a projection,
    // a node read, a field holding a reference as the node side
    "//x | ->link | %(t = $-:target::code; s = $-:source:.v) | :t:.v",
    // the quantified push (2026-09-07): the iteration loop
    "/a | .v(1) | .v($.v * 2){3} | .w($.v + 1){1;5}",
    // the node-id anchor and the shaped core keys (2026-09-07):
    // `((!N))` stands on a coordinate, `:%key` / `:@key` read
    // a key as a record / a list
    "/a | ((!3))::name | . | ((!3))/*:%provenance | . | $_:@origin | .k(((!3)):index + 1) | ((!$.k)):name",
    // the map pipe: transform, filter, slice within the topic
    "/a | @-::roles $| upper $| [$_ != \"x\"] $| [1..2]",
    // now() and call operands (2026-07-12, the duration-parsing
    // round; f(x, args) reflects as its (x | f(args)) desugaring)
    "/log/*[/at:: > now() - 12h] | (td(5d3h5min)) | (tp(\"02/15/2024\", \"%m/%d/%Y\"))",
    // navigation commands (2026-07-23, pipeline navigation): plain,
    // projected, root- and mark-anchored, quantified — a branch in
    // command position, wrapped in the nav kind
    "/teams/* | .team(::name) | /members/* | .who(::name) | %.",
    "/a .m | /b | ^/c:name | . | $$.m/d(->e)+::x",
    // the mark array (2026-07-24, marks symmetry): anonymous
    // marks, positional/recency/plural anchors — in branch and
    // in operand position
    "/a . /b .m | $$.1/c | $$./d | ((@))/e | ((@m))/f",
    "/a .m /b . /*[$$.2::x > 1][$$.::y = ((@))::z][((@m))::w]",
    // the record-field colon and the named-captures record
    // (rulings #47/#48): a field of the topic, of a register, of %+
    "/row | [::name == (/^(?<surname>[^,]+)/)] | %+:surname | [:n > 1] | .r | $.r:a:b | %+",
    // the record push, plain and enriched
    "/row | .r%(::x; n = 1) | .%%(k = 2) | $.r:n",
    // the list literal
    "/row | %(tags = @(::a; ::b); n = 1) | @(1; 2)",
    // concatenation (2026-10-20, draft 163): `++` merges by the
    // left side's shape, `++!` overwrites a record's fields (a row
    // on the right reflects as the record it spells), `+@+` appends
    // one item
    "/row | @(::a) ++ @(1) | ++! %(k = 2; ::b) | ++? %(k = 0) | +@+ @(2; 3)",
    // the expression head (2026-10-21, draft 164): a literal or a
    // constructor after a pipe opens an expression; after `@|` it
    // is one expression over the context
    "/row | 0 + $_ | %(v = $_) ++ %(w = 1) @| @(0; $_) ++ @(1)",
    // the quarq (2026-10-23, draft 166): `q(cmd)` a literal holding
    // a command as after a pipe, its body the node's children;
    // `| &$.p` the held quarq spliced at the recall
    "/row | .f(q(mean | $_ * 5.6)) | map(&$.f) | &$.f",
    "= #(--header=@(:zip<text>; :amount<float>)) | map(<int>; --to=:amount) | %(price<float> = :amount)",
    "= @(%(k = 1; v = 2)) | #(-i=:k) | .t | $.t[[1; 3]]:v | %(1 = $_; 2013-01-01 = 2)",
    "= 1 | ,a | $,a + 1 | %,",
    // v6 (2026-11-25): the private binder, written `.&t` and read
    // `$.&t`, in each of its pushes (a value's, a path's, a record's,
    // a mark, the attaching one) and reads: the name as written,
    // without the sigil, and the property `private`. The suffixed
    // appliers of a held quarq, whose suffix is the property `as`
    // (`!`, and `!!` where 0.74 wrote `#`): emitted since the
    // appliers were built and never in this corpus.
    "/row | .f(q(.&t(::a) | .&u($.&t + 1) | .&r%(x = $.&u) | .&m | $$.&m::a | .:&n(1) | :.&n)) | &$.f! | 1&$.f!!",
    // v6 additive growth (2026-11-25): the windowed push,
    // `.n@{sel}[span][cond](body)`: its span is a `span` child, the
    // kind a window's range already is, and a single offset a span
    // of the new kind `offset`; its condition a `filter` child
    // before the body. With it the aggregate push's two properties
    // that were emitted since they were built and never in this
    // corpus: `group`, the selector of the partition (2026-11-04),
    // and `private` (v6).
    "/row | .g(::a) | .t@[..0](sum) | .p@[-1]($_ ?? 0) | .k@{.g}[-1..1][::a > $.g](count) | .f(q(.&s@(sum) | $.&s)) | &$.f",
    // The kinds the corpus had left out (code review, 2026-11-10):
    // chain and coalesce, the default and strict holes, desc, index,
    // pairs, pattern and its star, project, range, table, through.
    "/a[10 <= ::n <= 20] | ::x ?? ::y",
    r#"/row | "${::name:-anon} ${::age:?no age}""#,
    "/rows/* @| sort_by(-::name; ::year)",
    "= @(1; 2; 3)[1]",
    "= %(@(a; b) = @(1; 2))",
    r#"/u[::tag == *"beta"*]"#,
    "= %(a = 1; b = 2):%(B = :b; :*)",
    "= @(1..3; 9)",
    "= #(%(1; 2); %(3; 4))",
    "/a | .r(::owner) | $.r::name",
    // v6 additive growth (2026-12-07, the table work of 0.78). The
    // fold over the rows, `t |{:k} cmd`: the node of the command it
    // folds carries the selector as written under `group`, as the
    // fold by a regula does, `@|{.g} cmd` (emitted since 2026-11-04
    // and never in this corpus). The windowed read,
    // `:c@{:k}[span]`: a `field` with its selector under `group`
    // and its span a `span` child. The item the star leaves out,
    // `-:c`: the kind `minus-item`.
    "/row | .g(::a) @|{.g} count",
    "/row | .g(::a) @|{.g} %($.g; n = count)",
    // (an expression under a fold: a command alone in the parenthesis
    // is the command since 0.80, `agg`, so the witness of `agg-expr`
    // there begins with its operand)
    "/row | .g(::a) @|{.g} ($_ | count) @|{.g} $.g",
    "/row @| # |{:a; :b} count | #(:*; -:count; p = :count@{:a}[-1]; w = (:count@[..0] | sum))",
    "/row @| # |{:a} %(n = count) | $_[:n > :n@[-1]] | map(:n - :n@{:a}[-1]; --to=:d)",
    "/row @| # |{:a} $_[:b > 1] |{:a} #(:b; :c)",
    "= %(a = 1; b = 2) | %(:*; -:b)",
];

/// kind → sorted property keys, as locked: every kind the reflector
/// emits (the corpus was completed on 2026-11-10 with chain,
/// coalesce, default, desc, index, pairs, pattern, project, range,
/// star, strict, table and through, emitted before and never locked).
const VOCABULARY: &[(&str, &[&str])] = &[
    // v6 additive growth: `group` on the command a fold folds
    // (2026-12-07; the fold by a regula emitted it before),
    // whatever its kind: `agg`, `agg-expr`, `agg-recall` and
    // `agg-record` after `@|{.g}`, `cmd` and `expr` after `|{:k}`.
    ("agg", &["form", "group", "lib", "name"]),
    ("agg-expr", &["form", "group"]),
    // v6 additive growth: `group` and `private` were emitted
    // before the windowed push and are locked with it
    ("agg-push", &["form", "group", "name", "private"]),
    ("agg-recall", &["form", "group", "ref"]),
    ("agg-record", &["enriched", "form", "group"]),
    // v1 additive growth: alt, group (2026-07-08, path patterns).
    ("alt", &["form"]),
    ("and", &["form"]),
    ("arith", &["form", "op"]),
    // v3 additive growth: attach (2026-10-31, the attaching push
    // `.:name(body)`, spec: Attached Regulae).
    ("attach", &["form", "name", "private"]),
    // v1 additive growth: mark key (2026-07-11, the (name)
    // anchor); the mark-array anchor keys (2026-07-24, marks
    // symmetry: (N), (.), (@), (@name)).
    // v2 additive growth: mark-back (2026-10-20, draft 163: the
    // mark counted back from the latest, `$$.-N` / `$$..`).
    (
        "branch",
        &[
            "anchored",
            "form",
            "mark",
            "mark-back",
            "mark-index",
            "mark-top",
            "marks-all",
            "marks-name",
            "node-id",
        ],
    ),
    // v1 additive growth: threads, piped (2026-07-11, @_ + inline
    // pipes).
    ("capture", &["form", "group"]),
    // v1 additive growth: captures, field (2026-08-27, rulings #47/#48).
    ("captures", &["form"]),
    ("chain", &["form", "ops"]),
    ("cmd", &["form", "group", "lib", "name"]),
    ("coalesce", &["form"]),
    ("compare", &["form", "op"]),
    // v1 additive growth: cond (2026-07-11, the conditional).
    // v2 additive growth: concat (2026-10-20, draft 163: `++`,
    // `++!` with overwrite, `+@+` with item); `++?` with keep
    // (2026-11-18).
    ("concat", &["form", "item", "keep", "overwrite"]),
    ("cond", &["form"]),
    ("context", &["form", "index"]),
    ("default", &["form"]),
    // v5 additive growth: deref (2026-11-24, `v[&::n]`: the
    // projection beneath).
    ("deref", &["form"]),
    ("desc", &["form"]),
    // v1 additive growth: edge (2026-07-09, the $- accessor).
    ("edge", &["form"]),
    // v1 additive growth: edges (2026-07-11, the @- plural).
    ("edges", &["form"]),
    ("expansion", &["form"]),
    ("expr", &["form", "group"]),
    ("expr-push", &["form", "name", "private"]),
    // v4 additive growth: fact (2026-11-21, `$iter`, `$steps`,
    // `$total`: a fact of a quantifier around the read, by its
    // word and its level) and facts (`@total`, the list of the
    // totals under every brace: the plural kind, as `topics`
    // beside `topic`).
    ("fact", &["form", "level", "name"]),
    ("facts", &["form", "level", "name"]),
    // v6 additive growth: `group`, the selector of a windowed
    // read (2026-12-07).
    ("field", &["form", "group", "name"]),
    ("fields-push", &["form"]),
    ("filter", &["form"]),
    // v1 additive growth: group (2026-07-08, path patterns). `cost`
    // and `braces` are the spec's (the vocabulary table: "`cost`? (the
    // last brace's cost function; absent for the signed sum),
    // `braces`? (the number of stacked braces; absent for one)") and
    // the reflection has emitted them since 2026-11-08; the lock had
    // neither, its corpus holding no budget (the review of
    // 2026-11-23).
    ("group", &["braces", "cost", "form", "max", "min", "reach"]),
    // v6 additive growth: group-count, thread-count (2026-12-01,
    // `$nthreads` and `$NTHREADS`).
    ("group-count", &["form"]),
    // v4 additive growth: group-ordinal, local-ordinal (2026-11-23,
    // `$thread` and `$ord`; `$THREAD` keeps ordinal).
    ("group-ordinal", &["form"]),
    ("index", &["form"]),
    // v1 additive growth: interp (2026-07-07, interpolation).
    ("interp", &["form"]),
    // the invoking position `_` (2026-10-18; the node was spelled
    // outer from 2026-07-07 to draft 151, the row renamed with the
    // spec's term, the only non-additive change in the lock)
    ("invoking", &["form"]),
    // v3 (2026-11-03): the compound kinds spelt with hyphens, the
    // grammar's rule names read as the engine invents a name.
    ("label-index", &["form"]),
    ("list", &["form"]),
    ("literal", &["form", "type", "value"]),
    ("local-ordinal", &["form"]),
    // v1 additive growth: map (2026-07-11, the $| pipe).
    ("map", &["form"]),
    // v1 additive growth: mark (2026-07-11, the mark store).
    ("mark", &["form", "name"]),
    // v1 additive growth: match/when (2026-07-11, the value
    // match).
    ("match", &["form"]),
    // v1 additive growth: nav (2026-07-23, pipeline navigation —
    // a branch in command position; its contents reflect with the
    // ordinary branch kinds).
    // v2 additive growth: the context family (2026-10-19, draft
    // 157): matrix (#* / ##*, ::side), positions (@@_), topics (@_).
    // v2 additive growth: view (2026-10-20, draft 163: `#.` the named
    // regulae, `#.*` every one; the context table `#_` a matrix of
    // the side `context`).
    ("matrix", &["form", "side", "view"]),
    // v6 additive growth: minus-item (2026-12-07, the item a
    // projector's star leaves out, `-:name`).
    ("minus-item", &["form", "name"]),
    ("nav", &["form"]),
    ("neg", &["form"]),
    ("not", &["form"]),
    // v1 additive growth: now (2026-07-12, the invocation instant;
    // call operands reflect as their (x | f(args)) desugaring).
    ("now", &["form"]),
    ("option", &["form", "name", "value"]),
    ("or", &["form"]),
    ("ordinal", &["form"]),
    ("pairs", &["form"]),
    ("parens", &["form"]),
    // v1 additive growth: anchored key (2026-07-11, ^-operands);
    // mark key same day (the (name) anchor); the mark-array
    // anchor keys (2026-07-24, marks symmetry).
    (
        "path",
        &[
            "anchored",
            // v3 additive growth: edge-end (2026-10-31, the edge's end
            // `$-:source` / `$-:target` as a node operand).
            "edge-end",
            "form",
            "mark",
            "mark-back",
            "mark-index",
            "mark-top",
            "marks-all",
            "marks-name",
            "node-id",
        ],
    ),
    ("pattern", &["form"]),
    // v1 additive growth: peer-reg (2026-09-07, the node read
    // `X:.r`; since 2026-10-31 the attached regula, the node operand
    // its child or absent for the current node).
    ("peer-reg", &["form", "private", "ref"]),
    ("piped", &["form"]),
    ("pipeline", &["form"]),
    // v2 additive growth: position (2026-10-18, the cursor `$$_`).
    ("position", &["form"]),
    ("positions", &["form"]),
    ("predicate", &["form", "from", "kind", "to", "value"]),
    ("project", &["form", "shape"]),
    ("projection", &["form", "key", "kind", "type"]),
    // v6 (2026-11-25): `private` on every kind that files or reads
    // a regula by a name (push, expr-push, subcontext, record-push,
    // attach; recall, peer-reg): present and true on a private
    // binder, `.&t`, absent on any other. `as` on splice: the
    // suffixed appliers' suffix.
    ("push", &["form", "name", "private"]),
    // v2 additive growth: quarq (2026-10-23, draft 166: the `q(…)`
    // literal; its body's commands are its children).
    ("quarq", &["form", "source"]),
    ("query", &["every", "form", "outer", "role"]),
    ("range", &["form"]),
    ("recall", &["form", "private", "ref"]),
    ("record-push", &["enriched", "form", "name", "private"]),
    // v2 additive growth: record-with as an operand (2026-10-20,
    // draft 162: the cursor record `_`, reflected as the record of
    // the topic and the position).
    ("record-with", &["form"]),
    // v1 additive growth: repeat (2026-09-07, the quantified push —
    // the iteration loop).
    ("repeat", &["form", "max", "min"]),
    ("seed", &["form"]),
    ("select", &["form"]),
    ("session-push", &["form", "name"]),
    ("session-read", &["form", "name"]),
    ("session-record", &["form"]),
    ("span", &["form", "from", "kind", "to"]),
    // v2 additive growth: splice (2026-10-23, draft 166: `| &$.p`,
    // the held quarq spliced at the recall).
    ("splice", &["as", "form", "ref"]),
    // v1 additive growth: spread (2026-07-11, | ... core syntax);
    // outer key added same day (| ...?, the OPTIONAL MATCH round).
    ("spread", &["form", "outer"]),
    ("star", &["form"]),
    (
        "step",
        &[
            "axis",
            "form",
            "label",
            "matcher",
            "matcher-kind",
            "property",
            "scope",
            "target",
        ],
    ),
    // v4 additive growth: steps (2026-11-21, `$STEPS`, the steps a
    // thread has taken since the query began).
    ("steps", &["form"]),
    ("strict", &["form", "message"]),
    ("subcontext", &["form", "name", "private"]),
    ("table", &["form"]),
    ("thread-count", &["form"]),
    ("through", &["form", "key"]),
    ("topic", &["form"]),
    ("topics", &["form"]),
    ("trait", &["alts", "form"]),
    // v1 additive growth: value-meta (2026-09-06, a value's `:key`
    // provenance projection).
    ("value-meta", &["form", "key", "shape"]),
    // v1 additive growth: when (2026-07-11, the switch's arm).
    ("when", &["form", "regex"]),
];

/// The kinds the vocabulary reserves and the reflector never emits:
/// `param`, a fragment parameter (a reflected query is expanded, so
/// no parameter is left in it).
const RESERVED: &[&str] = &["param"];

fn corpus_inventory() -> Vec<(String, Vec<String>)> {
    let mut union: Vec<(String, Vec<String>)> = Vec::new();
    for q in CORPUS {
        let arbor = QueryArbor::parse(q).unwrap_or_else(|e| panic!("corpus query {q:?}: {e}"));
        for (kind, keys) in arbor.inventory() {
            let entry = match union.iter_mut().find(|(k, _)| *k == kind) {
                Some((_, ks)) => ks,
                None => {
                    union.push((kind, Vec::new()));
                    &mut union.last_mut().expect("just pushed").1
                }
            };
            for key in keys {
                if !entry.contains(&key) {
                    entry.push(key);
                }
            }
        }
    }
    union.sort();
    for (_, keys) in &mut union {
        keys.sort();
    }
    union
}

#[test]
fn vocabulary_is_locked() {
    let locked: Vec<(String, Vec<String>)> = VOCABULARY
        .iter()
        .map(|(k, ps)| (k.to_string(), ps.iter().map(|p| p.to_string()).collect()))
        .collect();
    assert_eq!(
        corpus_inventory(),
        locked,
        "the reflection vocabulary drifted from the v6 lock: \
         extend the corpus/lock table && the spec's normative \
         table together, additively"
    );
}

/// Property values that tooling matches on are spellings; their sets
/// are part of the lock.
#[test]
fn spellings_are_locked() {
    let collect = |kind: &str, key: &str| -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for q in CORPUS {
            let arbor = QueryArbor::parse(q).unwrap();
            let mut stack = vec![arbor.root()];
            while let Some(n) = stack.pop() {
                stack.extend(arbor.children(n));
                if arbor.name(n).as_deref() == Some(kind)
                    && let Some(v) = arbor.property(n, key)
                {
                    out.insert(v.to_string());
                }
            }
        }
        out
    };
    let set =
        |items: &[&str]| -> BTreeSet<String> { items.iter().map(|s| s.to_string()).collect() };
    assert_eq!(
        collect("step", "axis"),
        set(&[
            "/", "//", "//?", "//!", "\\", "\\\\", "\\\\?", "\\\\!", ">", "<", ">>", ">>?", ">>!",
            "<<", "<<?", "<<!", "->", "<-", "--", "-->", "<--", "=>",
        ])
    );
    assert_eq!(
        collect("compare", "op"),
        set(&["=", "!=", "<", "<=", ">", ">=", "==", "!==", "*="])
    );
    assert_eq!(
        collect("arith", "op"),
        set(&["+", "-", "-.", "*", "div", "idiv", "mod"])
    );
    assert_eq!(
        collect("step", "matcher-kind"),
        set(&["name", "glob", "regex", "any", "dot"])
    );
    assert_eq!(collect("group", "reach"), set(&["?", "!"]));
    // the suffixed appliers: the closure, and the frozen closure
    // (`#` through vocabulary 5)
    assert_eq!(collect("splice", "as"), set(&["!", "!!"]));
    assert_eq!(
        collect("projection", "kind"),
        set(&["property", "core", "adapter"])
    );
    assert_eq!(
        collect("predicate", "kind"),
        set(&["expr", "index", "range"])
    );
    // (`offset`: a windowed push's single offset, v6 growth)
    assert_eq!(collect("span", "kind"), set(&["offset", "range"]));
    // the header option's list of names or projectors is one literal
    assert_eq!(
        collect("literal", "type"),
        // (`duration`: the corpus writes `12h` and `5d3h5min`, glued
        // literals since 2026-11-29 and spans; the reflector spelled
        // a span's type so before, for `12_h`, which no query of the
        // corpus wrote)
        set(&[
            "bool",
            "duration",
            "float",
            "instant",
            "int",
            "list",
            "null",
            "projector",
            "quantity",
            "text"
        ])
    );
    // a typed projector's declared type word, `*` under the star
    assert_eq!(collect("projection", "type"), set(&["float", "int"]));
}

#[test]
fn root_carries_the_version() {
    let arbor = QueryArbor::parse("/x").unwrap();
    assert_eq!(
        arbor.metadata(arbor.root(), "vocabulary"),
        Some(Value::Int(6))
    );
    assert_eq!(
        arbor.metadata(arbor.root(), "query"),
        Some(Value::Str("/x".to_string()))
    );
}

/// A reserved kind stays out of the lock table and out of every
/// reflection of the corpus: it is named by the vocabulary alone.
#[test]
fn reserved_kinds_are_never_emitted() {
    let emitted = corpus_inventory();
    for kind in RESERVED {
        assert!(
            VOCABULARY.iter().all(|(k, _)| k != kind),
            "`{kind}` is reserved and stands in the lock table"
        );
        assert!(
            emitted.iter().all(|(k, _)| k != kind),
            "`{kind}` is reserved and the corpus emits it"
        );
    }
}
