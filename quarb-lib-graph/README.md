# quarb-lib-graph

The graph algorithms of [Quarb](https://quarb.org), one path
language over everything tree-shaped. It holds the measures behind
the graph library, the commands under the prefix `graph:`:
PageRank, shortest distance and route, core number, betweenness,
closeness, connected components, articulation points, bridges,
triangles, communities and modularity.

It is a part of the engine and no adapter. The crate `quarb` is
built on it, and so is `quarb-web`, which computes the stored rank
of a site's pages with the same function. It uses no other crate
of the workspace. Its functions are pure, over a list of edges
between nodes numbered from zero: the engine frames the graph of a
query and hands the values back to the threads. Its work shows in
any query that names the library:

```text
$ qua --model hamlet.model '/characters/* @| graph:pagerank(--tie) | .:pr | %(::name; pr = round(:.pr; 3)) @| top(4; :pr)' hamlet.db
%(name = "Horatio"; pr = 0.075)
%(name = "Gertrude"; pr = 0.068)
%(name = "Hamlet"; pr = 0.065)
%(name = "Claudius"; pr = 0.065)

$ qua --model hamlet.model '/characters/* @| graph:distance(--tie; --from=/characters/hamlet) @| frequencies' hamlet.db
%(value = 1; n = 26)
%(value = 2; n = 6)
%(value = 0; n = 1)
```

The data are the characters of *Hamlet*, tied when they speak in
the same scene. The two files are at
<https://data.quarb.org/recipes/hamlet.model> and
<https://data.quarb.org/recipes/hamlet.db>.

A command of the library stands after `@|` and reads the nodes of
the context and the edges among them that its step names. Ten of
the twelve keep every thread in place, with the value of its node
as the new topic, and the push `| .:pr` attaches that value to the
node. `graph:bridges` and `graph:modularity` answer once for the
context.

## Where it is used

`qua` is the command-line tool, and the library is built into it:
`cargo install qua`. In Rust the functions are `pagerank`,
`distance`, `route`, `kcore`, `betweenness`, `closeness`,
`conncomp`, `artpoints`, `bridges`, `triangles`, `communities` and
`modularity`, over `quarb_lib_graph::Edges`, on
[docs.rs](https://docs.rs/quarb-lib-graph).

More in the [Graph Library Reference](https://quarb.org/graph-library.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
