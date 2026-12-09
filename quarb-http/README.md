# quarb-http

The HTTP client of [Quarb](https://quarb.org), one path language
over everything tree-shaped. The adapters that reach a service
over HTTP share it: every request goes through one agent with a
timeout on the connection and a timeout on reading and writing, so
a service that stops answering fails the query with a message. The
offline switch is here too, where every request to the network
passes.

It is no adapter and mounts nothing by itself, and it uses no
other crate of the workspace. Built on it are the session `quai`,
the crate `quarb-open`, which opens a target for every tool, and
the adapters `quarb-arangodb`, `quarb-athena`, `quarb-azlogs`,
`quarb-bigquery`, `quarb-cflogs`, `quarb-cosmos`, `quarb-cwlogs`,
`quarb-datastore`, `quarb-ddlogs`, `quarb-dynamodb`,
`quarb-firebase`, `quarb-firestore`, `quarb-gsheet`,
`quarb-neo4j`, `quarb-neptune`, `quarb-objstore` and
`quarb-sparql`.

The connection is given 30 seconds. Reading and writing are given
120 seconds, or the number of seconds that the variable
`QUARB_HTTP_TIMEOUT` holds.

The variable `QUARB_OFFLINE` keeps a run off the network. Set to
`1`, nothing on the network is reached, this machine's own
addresses included. Set to `localhost`, this machine's own
addresses are reached and nothing else: the name `localhost`, an
address in `127.0.0.0/8`, or `::1`. Set to `0` the switch is off,
as with the variable unset, and any other value refuses every
mount. A front end refuses a target where it is mounted, and the
agent's resolver holds every later request to the same rule.

## Where it is used

`qua` is the command-line tool: `cargo install qua`. In Rust the
crate has `agent`, the shared client, and for the switch the type
`Offline` and the functions `offline`, `check_url`, `check_tool`,
`refusal`, `url_hosts` and `this_machine`, on
[docs.rs](https://docs.rs/quarb-http). It re-exports `ureq`.

More in the manual, under
[Without the Network](https://quarb.org/manual.html#sec:offline).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
