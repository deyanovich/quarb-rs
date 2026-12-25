//! PostgreSQL adapter for the Quarb query engine.
//!
//! A thin catalog driver over the shared relational model
//! (`quarb-relational`): it connects with `tokio-postgres` (on an
//! internal current-thread runtime, so the public surface stays
//! synchronous), introspects one schema (`public`, or the one the
//! mount names, `?schema=archive`) through the
//! system catalogs (tables, columns, primary keys, foreign
//! keys), supplies rows lazily (a table whole only when a query
//! asks for all of it, else the rows a step lands on, by key), and
//! hands the result to [`RelationalModel`].
//!
//! Type mapping: booleans, the integer family, and the float
//! family arrive natively; text arrives as itself, a `bytea` as
//! bytes; every other type (numeric, dates, timestamps, uuid,
//! json, arrays, …) is selected with a `::text` cast, where
//! Quarb's numeric reading and comparisons take over — the same
//! posture as the CSV adapter. `NULL` is null.
//!
//! The arbor mapping and the foreign-key reference machinery (`-->`
//! chains, `->`/`<-` crosslinks, `<--` reverse resolution, the
//! table-naming hint) are documented on the shared model. The
//! catalog is read at connect and the rows as queries ask for
//! them. The adapter only ever issues SELECTs.

use quarb::{ArborAdapter, NodeId, Value};
use quarb_relational::{RelationalModel, RowSpec, TableSpec};
use tokio_postgres::types::Type;
use tokio_postgres::{Client, Row};

pub mod tls;

/// An error connecting to or loading a database.
#[derive(Debug, thiserror::Error)]
pub enum PostgresError {
    #[error("postgres: {}", tls::sentence(.0))]
    Postgres(#[from] tokio_postgres::Error),
    #[error("postgres: {0}")]
    Tls(String),
    #[error("postgres: {0}")]
    Schema(String),
    #[error("{0}")]
    Plan(String),
    #[error("postgres runtime: {0}")]
    Runtime(#[from] std::io::Error),
}

/// A statement's refusal as the model's reads tell it, "postgres:"
/// and the server's own words. The client's error prints "db error"
/// for whatever a server refused, and the server's sentence is the
/// error inside it: a whole read of a table whose column had been
/// renamed was told as "loading table 'authors': db error".
fn said(e: tokio_postgres::Error) -> String {
    PostgresError::Postgres(e).to_string()
}

impl From<tls::ConnectError> for PostgresError {
    fn from(e: tls::ConnectError) -> Self {
        match e {
            // (a failed handshake in one line, its cause in words:
            // under the client's error the chain printed the
            // library's debug form of it)
            tls::ConnectError::Server(e) if tls::failed_handshake(&e) => {
                PostgresError::Tls(tls::sentence(&e))
            }
            tls::ConnectError::Server(e) => PostgresError::Postgres(e),
            tls::ConnectError::Options(why) => PostgresError::Tls(why),
        }
    }
}

/// The schema a connection reads, in a catalogue statement: the one
/// the mount names (`?schema=archive`), which [`open`] keeps on the
/// connection, else `public`. Asked of the connection, so that every
/// question over it, the adapter's and a plan's alike, reads one
/// schema. (The seven statements said `'public'`: the user's ruling
/// AS140 (iii) of 2026-12-16.)
const SCHEMA: &str = "coalesce(nullif(current_setting('quarb.schema', true), ''), 'public')";

/// Connect by a connection string: the adapter's own `schema`,
/// `sslmode` and `sslrootcert` are taken out of it ([`tls`]) and the
/// rest is the client's. Under `schema=NAME` the connection reads
/// that schema and no other: its tables are the arbor's, and a
/// statement's bare table names are found there. A schema the
/// database does not have is refused, naming the ones it has.
async fn open(config: &str) -> Result<Client, PostgresError> {
    let (rest, taken) = tls::take_options(config, &["schema"]);
    let client = tls::connect_by(&rest).await?;
    let Some(schema) = taken.into_iter().next().flatten() else {
        return Ok(client);
    };
    let there = client
        .query(
            "SELECT schema_name::text FROM information_schema.schemata \
             WHERE schema_name !~ '^pg_' AND schema_name <> 'information_schema' \
             ORDER BY schema_name",
            &[],
        )
        .await?;
    let there: Vec<String> = there.iter().map(|r| r.get(0)).collect();
    if !there.contains(&schema) {
        return Err(PostgresError::Schema(format!(
            "schema={schema}: the database has no such schema (its schemas: {})",
            there.join(", ")
        )));
    }
    client
        .batch_execute(&format!(
            "SET search_path TO {}",
            quarb_relational::quote_double(&schema)
        ))
        .await?;
    client
        .query("SELECT set_config('quarb.schema', $1, false)", &[&schema])
        .await?;
    Ok(client)
}

/// A PostgreSQL database, materialized as an arbor.
pub struct PostgresAdapter {
    model: RelationalModel,
    /// The connection and the catalog the adapter was made of, for
    /// the door a session's cell asks over them
    /// ([`PostgresAdapter::door`]).
    rt: std::rc::Rc<tokio::runtime::Runtime>,
    client: std::rc::Rc<Client>,
    catalog: std::rc::Rc<Catalog>,
}

/// Whether `data_type` (as `information_schema` spells it) arrives
/// natively; anything else is selected with a `::text` cast.
fn native_type(data_type: &str) -> bool {
    matches!(
        data_type,
        "boolean"
            | "smallint"
            | "integer"
            | "bigint"
            | "real"
            | "double precision"
            | "text"
            | "character varying"
            | "character"
            // bytes as they are (spec: Bytes): cast to text a bytea
            // arrived as the letters of its hex form, `\x8950…`
            | "bytea"
    )
}

fn cell(row: &Row, i: usize) -> Result<Value, tokio_postgres::Error> {
    let ty = row.columns()[i].type_();
    let value = match *ty {
        Type::BOOL => row
            .get::<_, Option<bool>>(i)
            .map_or(Value::Null, Value::Bool),
        Type::INT2 => row
            .get::<_, Option<i16>>(i)
            .map_or(Value::Null, |n| Value::Int(n as i64)),
        Type::INT4 => row
            .get::<_, Option<i32>>(i)
            .map_or(Value::Null, |n| Value::Int(n as i64)),
        Type::INT8 => row.get::<_, Option<i64>>(i).map_or(Value::Null, Value::Int),
        Type::FLOAT4 => row
            .get::<_, Option<f32>>(i)
            .map_or(Value::Null, |f| Value::Float(f as f64)),
        Type::FLOAT8 => row
            .get::<_, Option<f64>>(i)
            .map_or(Value::Null, Value::Float),
        // a bytea holds bytes (spec: Bytes), on the adapter's own
        // fetch and from a pushed statement alike
        Type::BYTEA => row
            .try_get::<_, Option<Vec<u8>>>(i)?
            .map_or(Value::Null, Value::bin),
        // Non-native types are `::text`-cast on the adapter's own fetch
        // path, so this arm sees a real `text` column there. A full
        // pushdown (`raw_query`) can hand us a raw numeric/date/
        // timestamp/uuid/json column with no cast, though: decoding
        // that as `String` would panic, so use `try_get` and surface
        // the type error to the caller (qua then falls back to the scan
        // path) rather than aborting the process.
        _ => row
            .try_get::<_, Option<String>>(i)?
            .map_or(Value::Null, Value::Str),
    };
    Ok(value)
}

/// The catalog of the mount's schema as one reading of it holds it
/// ([`PostgresAdapter::introspect`]): the tables' specs, and beside
/// each column its type as `information_schema` spells it (which
/// decides the `::text` cast at fetch, and what a plan may take the
/// column for) and as PostgreSQL names it. The adapter is made of it,
/// and a plan's door answers its questions from it once it is held.
pub struct Catalog {
    specs: Vec<TableSpec>,
    types: Vec<Vec<String>>,
    udts: Vec<Vec<String>>,
}

/// A column's facts for a plan, with its type as
/// `information_schema` spells it.
type TypedFact = ((String, bool, bool, bool), String);

/// What a plan may take a column for, by its type: whether it is
/// numeric, whether it is JSON, and whether its text compares as the
/// engine reads it.
fn column_facts(data_type: &str, udt: &str) -> (bool, bool, bool) {
    let numeric = matches!(
        data_type,
        "smallint" | "integer" | "bigint" | "numeric" | "real" | "double precision"
    );
    let json = matches!(data_type, "json" | "jsonb");
    // A `char(n)` answers its padding and compares
    // without it ('Mars    ' = 'Mars'); a `citext`
    // compares without its case. Neither compares as the
    // engine reads it.
    // A bytea holds bytes, which to the engine have no
    // text (spec: Bytes): PostgreSQL reads a text literal
    // beside one as bytes and matches them, so no text
    // comparison of such a column is the scan's.
    let exact = data_type != "character" && udt != "citext" && data_type != "bytea";
    (numeric, json, exact)
}

impl Catalog {
    /// The facts of every column of `tables`, each a table the arbor
    /// lists under that very spelling: what the door's statement over
    /// the same views answers ([`column_catalog_on`]).
    fn facts_of(&self, tables: &[&str]) -> Vec<(String, bool, bool, bool)> {
        let typed = self.typed_facts_of(tables);
        typed.into_iter().map(|(fact, _)| fact).collect()
    }

    /// [`facts_of`](Self::facts_of), each with the column's type as
    /// `information_schema` spells it.
    fn typed_facts_of(&self, tables: &[&str]) -> Vec<TypedFact> {
        let mut out = Vec::new();
        for table in tables {
            let Some(t) = self.specs.iter().position(|s| s.name == *table) else {
                continue;
            };
            for (i, name) in self.specs[t].columns.iter().enumerate() {
                let (numeric, json, exact) = column_facts(&self.types[t][i], &self.udts[t][i]);
                out.push((
                    (name.clone(), numeric, json, exact),
                    self.types[t][i].clone(),
                ));
            }
        }
        out
    }

    /// A column's type as `information_schema` spells it.
    fn data_type(&self, table: &str, column: &str) -> Option<&str> {
        let t = self.specs.iter().position(|s| s.name == table)?;
        let i = self.specs[t].columns.iter().position(|c| c == column)?;
        Some(self.types[t][i].as_str())
    }
}

impl PostgresAdapter {
    /// Hold the crosslinks of these labels in memory (the mount's
    /// `crosslinks=order,customer`, written in the URL's query
    /// string): see [`RelationalModel::hold_crosslinks`].
    pub fn hold_crosslinks(&mut self, labels: &[String]) -> Result<(), String> {
        self.model.hold_crosslinks(labels)
    }

    /// Connect and materialize the `public` schema. `config` is a
    /// `tokio-postgres` connection string — URL form
    /// (`postgres://user@host:port/db`) or keyword form
    /// (`host=/run/postgresql user=me dbname=db`), with `sslmode`
    /// and `sslrootcert` as PostgreSQL's own client reads them
    /// ([`tls`]), and `schema=NAME` for a schema other than `public`.
    pub fn connect(config: &str) -> Result<Self, PostgresError> {
        Self::connect_impl(config, None)
    }

    /// [`connect`], with one table's fetch filtered by a WHERE
    /// clause (partial pushdown; the engine re-applies the
    /// predicates).
    pub fn connect_filtered(
        config: &str,
        table: &str,
        where_sql: &str,
    ) -> Result<Self, PostgresError> {
        Self::connect_impl(config, Some((table.to_string(), where_sql.to_string())))
    }

    fn connect_impl(config: &str, filter: Option<(String, String)>) -> Result<Self, PostgresError> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        // Introspect the catalog now; keep the runtime, client, and
        // connection driver alive inside the fetcher so each table's
        // rows can stream on first touch.
        let (client, catalog) = rt.block_on(async {
            let client = open(config).await?;
            let catalog = Self::introspect(&client).await?;
            Ok::<_, PostgresError>((client, catalog))
        })?;
        Ok(Self::over(
            std::rc::Rc::new(rt),
            std::rc::Rc::new(client),
            std::rc::Rc::new(catalog),
            filter,
        ))
    }

    /// The adapter over the connection a plan's door holds, with the
    /// catalog the door read where it read one
    /// (`SQL-OPTIMIZATION.md`, section 7, item 2). A query whose plan
    /// was declined, and one that sends a prefilter ahead of the
    /// engine, asked the door its questions and then connected a
    /// second time for the adapter, which read the catalog again: two
    /// connections and two readings for one run.
    pub fn from_door(
        door: PlanDoor,
        filter: Option<(String, String)>,
    ) -> Result<Self, PostgresError> {
        let PlanDoor {
            rt,
            client,
            catalog,
            ..
        } = door;
        let catalog = match catalog.into_inner() {
            Some(held) => held,
            None => std::rc::Rc::new(rt.block_on(Self::introspect(&client))?),
        };
        Ok(Self::over(rt, client, catalog, filter))
    }

    /// The door of a session's cell, over the adapter that stands:
    /// its connection, and the catalog it read at the mount, so a
    /// plan's questions of the catalog are lookups and its statement
    /// goes over the session's own connection
    /// (`SQL-OPTIMIZATION.md`, section 7, item 6). What a door asks
    /// of the rows (whether a column holds a nan) it asks anew.
    pub fn door(&self) -> PlanDoor {
        PlanDoor {
            rt: self.rt.clone(),
            client: self.client.clone(),
            catalog: std::cell::OnceCell::from(self.catalog.clone()),
            nans: Default::default(),
        }
    }

    /// [`door`](Self::door) with no catalog held: its first question
    /// reads the database's catalog as it stands now, where a
    /// session asks whether the one it holds is stale.
    pub fn door_anew(&self) -> PlanDoor {
        PlanDoor {
            rt: self.rt.clone(),
            client: self.client.clone(),
            catalog: std::cell::OnceCell::new(),
            nans: Default::default(),
        }
    }

    /// The relational model behind the adapter, on which a session
    /// sets a cell's prefilter (`RelationalModel::filter_listing`).
    pub fn model(&self) -> &RelationalModel {
        &self.model
    }

    /// The adapter over an open connection and its catalog.
    fn over(
        rt: std::rc::Rc<tokio::runtime::Runtime>,
        client: std::rc::Rc<Client>,
        catalog: std::rc::Rc<Catalog>,
        filter: Option<(String, String)>,
    ) -> Self {
        let (door_rt, door_client, door_catalog) = (rt.clone(), client.clone(), catalog.clone());
        let specs = catalog.specs.clone();
        // One row source with an optional WHERE: the whole read, the
        // listing under a pushed-down filter, and the keyed read a
        // step makes (`WHERE key IN (…)`) all derive from it.
        let (rt2, client2) = (rt.clone(), client.clone());
        let (rt3, client3) = (rt.clone(), client.clone());
        let (rt4, client4) = (rt.clone(), client.clone());
        let types = catalog.clone();
        let streamed_types = catalog;
        let model = RelationalModel::lazy_where(
            specs,
            std::rc::Rc::new(
                move |t: usize, spec: &TableSpec, w: Option<&str>, k: Option<usize>| {
                    rt.block_on(Self::fetch_rows(&client, spec, &types.types[t], w, k))
                        .map_err(said)
                },
            ),
            filter,
            quarb_relational::quote_double,
        )
        // A whole read hands its rows over as the cursor yields them:
        // no vector of the table stands beside the model.
        .with_row_stream(Box::new(move |t, spec, sink| {
            rt4.block_on(Self::stream_rows(
                &client4,
                spec,
                &streamed_types.types[t],
                None,
                None,
                sink,
            ))
            .map_err(said)
        }))
        // the exact count of a table not read (the pushdown scanning
        // round, 2026-11-06)
        .with_counter(Box::new(move |_, spec| {
            rt3.block_on(async {
                let row = client3
                    .query_one(
                        &format!(
                            "SELECT count(*) FROM {}",
                            quarb_relational::quote_double(&spec.name)
                        ),
                        &[],
                    )
                    .await?;
                Ok::<_, tokio_postgres::Error>(row.get::<_, i64>(0).max(0) as usize)
            })
            .map_err(said)
        }))
        // The planner's estimate, with nothing run: `EXPLAIN` gives
        // the rows it expects and their average width.
        .with_estimator(std::rc::Rc::new(move |_, spec, equals| {
            let sql = format!(
                "EXPLAIN SELECT * FROM {}{}",
                quarb_relational::quote_double(&spec.name),
                quarb_relational::where_suffix(spec, equals, quarb_relational::quote_double)
            );
            let rows = rt2
                .block_on(client2.query(sql.as_str(), &[]))
                .map_err(said)?;
            let line: String = rows.first().ok_or("an empty plan")?.get(0);
            let n = quarb_relational::plan_number(&line, "rows=").ok_or("no row estimate")?;
            Ok(quarb_relational::planner_estimate(
                n,
                quarb_relational::plan_number(&line, "width="),
                false,
            ))
        }));
        PostgresAdapter {
            model,
            rt: door_rt,
            client: door_client,
            catalog: door_catalog,
        }
    }

    /// The catalog: every table's spec in the mount's schema, plus
    /// its columns' catalog types (which decide the `::text` casts at
    /// fetch).
    ///
    /// Read set-based: four statements for the whole schema, sent
    /// together, whatever the number of its tables. It was one
    /// statement for the tables' names and then three for every
    /// table, each awaited before the next: 1 + 3T statements at two
    /// round trips each, which over a link of 100 ms was 126 s for a
    /// schema of 200 tables (`SQL-OPTIMIZATION.md`, sections 5.1 and
    /// 5.3). The statements read the views the loop read, with the
    /// table's name selected in place of the test on it, so the
    /// tables listed, their columns and their keys are the same:
    /// base tables of the mount's schema, a primary key by its
    /// ordinal positions, a foreign key of one column.
    async fn introspect(client: &Client) -> Result<Catalog, tokio_postgres::Error> {
        let tables = format!(
            "SELECT table_name FROM information_schema.tables \
             WHERE table_schema = {SCHEMA} AND table_type = 'BASE TABLE' \
             ORDER BY table_name"
        );
        // Columns, in ordinal order, with their catalog types. (The
        // view lists a view's columns too: a table that is no base
        // table is left out below.)
        let columns = format!(
            "SELECT table_name, column_name, data_type, udt_name \
             FROM information_schema.columns \
             WHERE table_schema = {SCHEMA} \
             ORDER BY table_name, ordinal_position"
        );
        // The primary keys (a key of one column names the rows).
        let primary = format!(
            "SELECT tc.table_name, kcu.column_name \
             FROM information_schema.table_constraints tc \
             JOIN information_schema.key_column_usage kcu \
               ON tc.constraint_name = kcu.constraint_name \
              AND tc.table_schema = kcu.table_schema \
              AND tc.table_name = kcu.table_name \
             WHERE tc.table_schema = {SCHEMA} \
               AND tc.constraint_type = 'PRIMARY KEY' \
             ORDER BY tc.table_name, kcu.ordinal_position"
        );
        // Declared foreign keys. Read straight from `pg_catalog`:
        // `conkey`/`confkey` are parallel column-number arrays, so
        // unnesting them together (`WITH ORDINALITY` keeps them in
        // lockstep) pairs each referencing column with its own
        // referenced column. Keying on `conrelid` (the owning
        // table) also avoids the information_schema hazard that
        // constraint names collide across tables. A key of
        // several columns declares no reference
        // (`quarb_relational::one_column_keys`, said here in the
        // query: `conkey` of length one).
        let foreign = format!(
            "SELECT c.relname, a.attname, cf.relname, af.attname \
             FROM pg_catalog.pg_constraint con \
             JOIN pg_catalog.pg_class c ON c.oid = con.conrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_catalog.pg_class cf ON cf.oid = con.confrelid \
             JOIN LATERAL unnest(con.conkey, con.confkey) \
                  WITH ORDINALITY AS k(conkey, confkey, ord) ON true \
             JOIN pg_catalog.pg_attribute a \
               ON a.attrelid = con.conrelid AND a.attnum = k.conkey \
             JOIN pg_catalog.pg_attribute af \
               ON af.attrelid = con.confrelid AND af.attnum = k.confkey \
             WHERE con.contype = 'f' AND n.nspname = {SCHEMA} \
               AND array_length(con.conkey, 1) = 1 \
             ORDER BY c.relname, con.oid, k.ord"
        );
        // (polled together, the client sends the four in one go and
        // reads their answers as they come: no statement waits for
        // the one before it)
        let (table_rows, column_rows, primary_rows, foreign_rows) =
            futures_util::future::try_join4(
                client.query(tables.as_str(), &[]),
                client.query(columns.as_str(), &[]),
                client.query(primary.as_str(), &[]),
                client.query(foreign.as_str(), &[]),
            )
            .await?;

        let names: Vec<String> = table_rows.iter().map(|r| r.get(0)).collect();
        let at: std::collections::HashMap<&str, usize> = names
            .iter()
            .enumerate()
            .map(|(i, name)| (name.as_str(), i))
            .collect();
        // each table's rows of the three answers, in the answers'
        // order (a table's own order within it)
        let mut cols_of: Vec<Vec<&tokio_postgres::Row>> = vec![Vec::new(); names.len()];
        for r in &column_rows {
            if let Some(&t) = at.get(r.get::<_, &str>(0)) {
                cols_of[t].push(r);
            }
        }
        let mut pk_of: Vec<Vec<String>> = vec![Vec::new(); names.len()];
        for r in &primary_rows {
            if let Some(&t) = at.get(r.get::<_, &str>(0)) {
                pk_of[t].push(r.get(1));
            }
        }
        let mut fk_of: Vec<Vec<(String, String, String)>> = vec![Vec::new(); names.len()];
        for r in &foreign_rows {
            if let Some(&t) = at.get(r.get::<_, &str>(0)) {
                fk_of[t].push((r.get(1), r.get(2), r.get(3)));
            }
        }

        let mut specs = Vec::with_capacity(names.len());
        let mut all_types = Vec::with_capacity(names.len());
        let mut all_udts = Vec::with_capacity(names.len());
        for (t, name) in names.iter().enumerate() {
            let cols = &cols_of[t];
            let columns: Vec<String> = cols.iter().map(|r| r.get(1)).collect();
            let types: Vec<String> = cols.iter().map(|r| r.get(2)).collect();
            all_udts.push(cols.iter().map(|r| r.get::<_, String>(3)).collect());
            // The type as PostgreSQL names it (`varchar`, `int4`,
            // `timestamptz`; an array's element type behind its
            // underscore), the cells' type trait.
            let column_types: Vec<String> = cols
                .iter()
                .map(|r| r.get::<_, String>(3).trim_start_matches('_').to_string())
                .collect();
            // a json or jsonb column declares its cells' notation
            // (spec: Grafting)
            let json_columns: Vec<usize> = types
                .iter()
                .enumerate()
                .filter(|(_, t)| t.eq_ignore_ascii_case("json") || t.eq_ignore_ascii_case("jsonb"))
                .map(|(i, _)| i)
                .collect();

            // The primary key (single-column keys name the rows).
            let pk_cols = &pk_of[t];
            let pk = (pk_cols.len() == 1)
                .then(|| columns.iter().position(|c| *c == pk_cols[0]))
                .flatten();
            // (the declared primary key's columns, in the key's
            // order: the rows come by ordinal position)
            let key: Vec<usize> = pk_cols
                .iter()
                .filter_map(|col| columns.iter().position(|c| c == col))
                .collect();

            let mut fks = Vec::new();
            for (from, target, to) in &fk_of[t] {
                if let Some(idx) = columns.iter().position(|c| c == from) {
                    fks.push((idx, target.clone(), to.clone()));
                }
            }

            specs.push(TableSpec {
                name: name.clone(),
                columns,
                pk,
                key,
                fks,
                json_columns,
                column_types,
                stored: None,
            });
            all_types.push(types);
        }
        Ok(Catalog {
            specs,
            types: all_types,
            udts: all_udts,
        })
    }

    /// One table's rows as a vector: native types bare, the rest
    /// cast to text; row order follows the key when one names rows.
    async fn fetch_rows(
        client: &Client,
        spec: &TableSpec,
        types: &[String],
        where_sql: Option<&str>,
        limit: Option<usize>,
    ) -> Result<Vec<RowSpec>, tokio_postgres::Error> {
        let mut out = Vec::new();
        Self::stream_rows(client, spec, types, where_sql, limit, &mut |r| out.push(r)).await?;
        Ok(out)
    }

    /// The same rows handed over one at a time, in the same order,
    /// as the cursor yields them.
    async fn stream_rows(
        client: &Client,
        spec: &TableSpec,
        types: &[String],
        where_sql: Option<&str>,
        limit: Option<usize>,
        sink: &mut dyn FnMut(RowSpec),
    ) -> Result<(), tokio_postgres::Error> {
        let select: Vec<String> = spec
            .columns
            .iter()
            .zip(types)
            .map(|(c, t)| {
                let q = quarb_relational::quote_double(c);
                if native_type(t) {
                    q
                } else {
                    format!("{q}::text")
                }
            })
            .collect();
        // Qualify with the table name so a non-native pk (selected as
        // `"pk"::text`, whose output column is also named `pk`) sorts by
        // the raw column, not the text-cast alias — lexicographic vs.
        // numeric — keeping this in step with `raw_query`'s qualified
        // `ORDER BY "t"."pk"`.
        let order = match spec.pk {
            Some(i) => format!(" ORDER BY \"{}\".\"{}\"", spec.name, spec.columns[i]),
            None => String::new(),
        };
        let filter = match where_sql {
            Some(w) => format!(" WHERE {w}"),
            None => String::new(),
        };
        // a prefix: the first rows in the order the whole read uses
        let cut = limit.map(|k| format!(" LIMIT {k}")).unwrap_or_default();
        // a row cursor: the rows arrive one at a time and are kept
        // only in the model's own shape
        let stream = client
            .query_raw(
                &format!(
                    "SELECT {} FROM {}{filter}{order}{cut}",
                    select.join(", "),
                    quarb_relational::quote_double(&spec.name)
                ),
                std::iter::empty::<&(dyn tokio_postgres::types::ToSql + Sync)>(),
            )
            .await?;
        futures_util::pin_mut!(stream);
        let mut i = 0i64;
        while let Some(r) = futures_util::TryStreamExt::try_next(&mut stream).await? {
            let values = (0..spec.columns.len())
                .map(|c| cell(&r, c))
                .collect::<Result<Vec<_>, _>>()?;
            i += 1;
            sink(RowSpec {
                rowid: Some(i),
                values,
            });
        }
        Ok(())
    }

    /// A human-readable locator: `/table/key` for rows.
    /// Surface a filtered fetch's error now (see
    /// `RelationalModel::prefetch`): the partial-pushdown caller
    /// falls back to the scan instead of answering empty.
    pub fn prefetch(&self, table: &str) -> Result<(), String> {
        self.model.prefetch(table)
    }

    /// Whether the filter set for `table` is declined, the table
    /// being read whole (see `RelationalModel::declines_filter`).
    pub fn declines_filter(&self, table: &str) -> Option<usize> {
        self.model.declines_filter(table)
    }

    pub fn locator(&self, node: NodeId) -> String {
        self.model.locator(node)
    }
}

/// Execute pushed-down SQL directly: the column names and rows,
/// ordered by `order_table`'s key when one is given (the pushdown
/// contract: row order must match the adapter's document order).
/// The catalog for a plan's column types: every column of `tables`
/// with whether its type is numeric, and whether it is JSON. A sort,
/// a fold and a distinct count are the scan's only over a numeric
/// column, and PostgreSQL would run them over a text one by its own
/// collation and grouping: the caller asks here first.
pub fn column_catalog(
    config: &str,
    tables: &[&str],
) -> Result<Vec<(String, bool, bool, bool)>, PostgresError> {
    PlanDoor::connect(config)?.column_catalog(tables)
}

/// [`column_catalog`], over a connection that is open.
async fn column_catalog_on(
    client: &Client,
    tables: &[&str],
) -> Result<Vec<(String, bool, bool, bool)>, PostgresError> {
    let typed = column_catalog_typed(client, tables).await?;
    Ok(typed.into_iter().map(|(fact, _)| fact).collect())
}

/// [`column_catalog_on`], each column with its type as
/// `information_schema` spells it.
async fn column_catalog_typed(
    client: &Client,
    tables: &[&str],
) -> Result<Vec<TypedFact>, PostgresError> {
    let mut catalog = Vec::new();
    for table in tables {
        let cols = client
            .query(
                // The table as the arbor lists it: a base table of
                // the schema, under this very spelling. The catalog
                // lists a view's columns too, and a statement reads
                // a view, which the scan does not list: a name the
                // scan has no table for has no column here, and a
                // plan over it is not run (the review of 2026-12-17,
                // bridges B-P2).
                &format!(
                    "SELECT c.column_name, c.data_type, c.udt_name \
                     FROM information_schema.columns c \
                     JOIN information_schema.tables t \
                       ON t.table_schema = c.table_schema AND t.table_name = c.table_name \
                     WHERE c.table_schema = {SCHEMA} AND c.table_name = $1 \
                       AND t.table_type = 'BASE TABLE' \
                     ORDER BY c.ordinal_position"
                ),
                &[table],
            )
            .await?;
        for r in &cols {
            let name: String = r.get(0);
            let data_type: String = r.get(1);
            let udt: String = r.get(2);
            let (numeric, json, exact) = column_facts(&data_type, &udt);
            catalog.push(((name, numeric, json, exact), data_type));
        }
    }
    Ok(catalog)
}

/// A plan's float sums in the form that adds in key order (0.71).
/// PostgreSQL adds a float column plainly, and under a parallel plan
/// in whatever order its workers return: the last digits of a sum
/// move from run to run. `sum(x ORDER BY key)` adds in the order the
/// scan reads the rows, the same number every run (the engine's own
/// is the careful sum, which may still differ from it in the last
/// digits). A four-byte column is widened first: PostgreSQL would
/// add it in four bytes, the engine reads each cell as a double.
/// `None` for a column that is no float, where SUM is exact; a table
/// with no single-column key keeps the plain sum.
pub fn float_sum_forms(
    config: &str,
    sums: &[quarb_relational::FloatSum<'_>],
) -> Result<Vec<Option<String>>, PostgresError> {
    PlanDoor::connect(config)?.float_sum_forms(sums)
}

/// [`float_sum_forms`], by the catalog its door holds: a column's
/// type and a table's key are looked up there. (A statement asked
/// the type of each summed column, beside the reading of the
/// catalog that the key had already cost.)
fn float_sum_forms_by(
    catalog: &Catalog,
    sums: &[quarb_relational::FloatSum<'_>],
) -> Vec<Option<String>> {
    let specs = catalog.specs.as_slice();
    let mut forms = Vec::new();
    for s in sums {
        let value = match catalog.data_type(s.table, s.column) {
            Some("double precision") => s.column_sql.to_string(),
            Some("real") => format!("({})::float8", s.column_sql),
            _ => {
                forms.push(None);
                continue;
            }
        };
        let key_of = |table: &str| {
            specs
                .iter()
                .find(|t| t.name == table)
                .and_then(|t| t.pk.map(|i| t.columns[i].clone()))
        };
        let keys = s.keys(&key_of, &|t, k| format!("\"{t}\".\"{k}\""));
        let f = if s.mean { "avg" } else { "sum" };
        forms.push(match keys {
            Some(keys) => Some(format!("{f}({value} ORDER BY {keys})")),
            None if value != s.column_sql => Some(format!("{f}({value})")),
            None => None,
        });
    }
    forms
}

pub fn raw_query(
    config: &str,
    sql: &str,
    order: &quarb_relational::PlanOrder<'_>,
    join_left: Option<(&str, &[String])>,
) -> Result<(Vec<String>, Vec<Vec<Value>>), PostgresError> {
    PlanDoor::connect(config)?.raw_query(sql, order, join_left)
}

/// The first part of [`raw_query`], over a connection that is open:
/// the joined table bound by a unique key.
async fn joined_by_a_unique_key(
    client: &Client,
    join_left: Option<(&str, &[String])>,
) -> Result<(), PostgresError> {
    // A first-witness JOIN is the engine's only where the ON
    // binds the joined table by a unique key (0.72: the catalog
    // is asked; every such plan was declined before). The keys:
    // the valid unique indexes over plain columns, none partial,
    // their key columns alone (an INCLUDE column is no key).
    if let Some((table, cols)) = join_left {
        let rows = client
            .query(
                &format!(
                    "SELECT i.indexrelid::bigint, a.attname::text \
                     FROM pg_index i \
                     JOIN pg_class c ON c.oid = i.indrelid \
                     JOIN pg_namespace n ON n.oid = c.relnamespace \
                     CROSS JOIN LATERAL unnest(i.indkey::int2[]) WITH ORDINALITY AS k(attnum, ord) \
                     JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum = k.attnum \
                     WHERE n.nspname = {SCHEMA} AND c.relname = $1 \
                       AND i.indisunique AND i.indisvalid \
                       AND i.indpred IS NULL AND i.indexprs IS NULL \
                       AND k.ord <= i.indnkeyatts \
                     ORDER BY 1, k.ord"
                ),
                &[&table],
            )
            .await?;
        let mut keys: Vec<(i64, Vec<String>)> = Vec::new();
        for r in &rows {
            let (index, column): (i64, String) = (r.get(0), r.get(1));
            match keys.last_mut() {
                Some((last, columns)) if *last == index => columns.push(column),
                _ => keys.push((index, vec![column])),
            }
        }
        let keys: Vec<Vec<String>> = keys.into_iter().map(|(_, c)| c).collect();
        if !quarb_relational::binds_unique_key(&keys, cols) {
            return Err(PostgresError::Plan(
                quarb_relational::not_bound_by_a_unique_key(table),
            ));
        }
    }
    Ok(())
}

/// The rest of [`raw_query`], over a connection that is open: the
/// statement with the plan's order, run. `specs` are the tables'
/// specs, read by the door where the order asks for a key.
async fn ordered_statement_on(
    client: &Client,
    specs: Option<&[TableSpec]>,
    sql: &str,
    order: &quarb_relational::PlanOrder<'_>,
) -> Result<(Vec<String>, Vec<Vec<Value>>), PostgresError> {
    // The plan's order: its own sort where it has one, then
    // the primary keys the whole reads are ordered by. A plan
    // that needs a key a table lacks could not keep the scan's
    // order, and declines.
    let sql = match specs {
        Some(specs) => {
            let key_of = |name: &str| {
                specs
                    .iter()
                    .find(|s| s.name == name)
                    .and_then(|s| s.pk.map(|i| s.columns[i].clone()))
            };
            let clause =
                quarb_relational::order_clause(order, &key_of, &|t, k| format!("\"{t}\".\"{k}\""))
                    .map_err(PostgresError::Plan)?;
            format!("{sql}{clause}")
        }
        None => sql.to_string(),
    };
    // --explain prints what ran: the ORDER BY key is a
    // catalog lookup made here, so the final statement
    // exists nowhere earlier.
    quarb_relational::record_executed(&sql);
    let rows = client.query(&sql, &[]).await?;
    let cols: Vec<String> = rows
        .first()
        .map(|r| r.columns().iter().map(|c| c.name().to_string()).collect())
        .unwrap_or_default();
    let out = rows
        .iter()
        .map(|r| {
            (0..r.columns().len())
                .map(|i| cell(r, i))
                .collect::<Result<Vec<_>, _>>()
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((cols, out))
}

/// One connection for the length of a plan (the review of
/// 2026-11-23, adapters R4): the catalog its column types are held
/// against, the forms of its float sums and the statement itself are
/// asked over it, and the tables' specs are read once. (Each
/// question connected again, and a plan with a sum read the whole
/// catalog twice: three connections and two catalogs for one pushed
/// sum. [`column_catalog`], [`float_sum_forms`] and [`raw_query`]
/// are this door opened for one question.)
pub struct PlanDoor {
    rt: std::rc::Rc<tokio::runtime::Runtime>,
    client: std::rc::Rc<Client>,
    catalog: std::cell::OnceCell<std::rc::Rc<Catalog>>,
    /// Whether a column holds a nan, by table and column, as it was
    /// answered ([`PlanDoor::column_catalog_asked`]).
    nans: std::cell::RefCell<std::collections::HashMap<(String, String), bool>>,
}

impl PlanDoor {
    /// Connect. `config` is as [`PostgresAdapter::connect`] takes it.
    pub fn connect(config: &str) -> Result<Self, PostgresError> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        // (the connection's driver is a task of this runtime: it
        // runs while a question is asked, as the adapter's does)
        let client = rt.block_on(open(config))?;
        Ok(PlanDoor {
            rt: std::rc::Rc::new(rt),
            client: std::rc::Rc::new(client),
            catalog: std::cell::OnceCell::new(),
            nans: Default::default(),
        })
    }

    /// The schema's catalog, read at the first question that needs
    /// it and kept: four statements sent together
    /// ([`PostgresAdapter::introspect`]).
    fn catalog(&self) -> Result<&Catalog, PostgresError> {
        if self.catalog.get().is_none() {
            let read = self
                .rt
                .block_on(PostgresAdapter::introspect(&self.client))?;
            let _ = self.catalog.set(std::rc::Rc::new(read));
        }
        Ok(self
            .catalog
            .get()
            .expect("the catalog was just read")
            .as_ref())
    }

    /// Read the catalog now, where the run will need it whole: a
    /// plan in a table's key order, a plan with a float sum, and
    /// every run that ends in the adapter ([`PostgresAdapter::from_door`]).
    /// The door's later questions are then lookups in it.
    pub fn hold_catalog(&self) -> Result<(), PostgresError> {
        self.catalog().map(|_| ())
    }

    /// The columns of `table` as the door's catalog lists them, in
    /// the catalog's order; none where it lists no such table. Read
    /// as the adapter reads its own, so that a session holds the two
    /// lists against each other.
    pub fn columns_listed(&self, table: &str) -> Result<Vec<String>, PostgresError> {
        let specs = &self.catalog()?.specs;
        Ok(specs
            .iter()
            .find(|s| s.name == table)
            .map(|s| s.columns.clone())
            .unwrap_or_default())
    }

    /// For the prefilter of a `top` or `bottom` that answers rows
    /// (`quarb_sql::top_rows_where`): the key column of `table` as
    /// the door's statements write it, quoted, where a single column
    /// is its key and the scan reads `column` as a number, with the
    /// database's test that such a number is nan where the column
    /// may hold one (`{}` for the column). The database's order of
    /// the column is then the engine's. A decimal is read as its
    /// text, which the command orders as a text: no key is answered
    /// for one.
    /// With no column, for a cut of the first or the last rows
    /// (`quarb_sql::head_rows_where`): the key alone, whose order is
    /// the table's whatever its type.
    pub fn top_rows_key(
        &self,
        table: &str,
        column: Option<&str>,
    ) -> Result<Option<(String, Option<&'static str>)>, PostgresError> {
        let catalog = self.catalog()?;
        let is_nan = match column.map(|column| catalog.data_type(table, column)) {
            None => None,
            Some(Some("smallint" | "integer" | "bigint")) => None,
            Some(Some("real" | "double precision")) => Some("{} = 'NaN'"),
            Some(_) => return Ok(None),
        };
        let spec = catalog.specs.iter().find(|s| s.name == table);
        let key = spec.and_then(|s| Some(quarb_relational::quote_double(&s.columns[s.pk?])));
        Ok(key.map(|key| (key, is_nan)))
    }

    /// The catalog for a plan's column types: see [`column_catalog`].
    /// From the catalog the door holds, where it holds one; else one
    /// statement over the plan's tables, which is all an unordered
    /// aggregate of a one-shot run asks of the catalog.
    pub fn column_catalog(
        &self,
        tables: &[&str],
    ) -> Result<Vec<(String, bool, bool, bool)>, PostgresError> {
        match self.catalog.get() {
            Some(held) => Ok(held.facts_of(tables)),
            None => self.rt.block_on(column_catalog_on(&self.client, tables)),
        }
    }

    /// The table and the key column `column` of `table` refers to,
    /// by the one foreign key the catalog declares for it
    /// (`quarb_relational::reference_target`): for a plan that
    /// follows the reference in its statement.
    pub fn reference_target(
        &self,
        table: &str,
        column: &str,
    ) -> Result<Option<(String, String)>, PostgresError> {
        let specs = &self.catalog()?.specs;
        Ok(quarb_relational::reference_target(specs, table, column))
    }

    /// [`column_catalog`](Self::column_catalog) for a plan that takes
    /// the columns `numeric` for numbers. A float is no number where
    /// it is nan, and the database orders one above every number:
    /// its `>` holds of it, its descending order begins with it, its
    /// MAX answers it, where the engine's comparison is false, its
    /// order ends with it and its reducers pass over it. A column of
    /// a type that keeps one is numeric here only where the table
    /// holds none in it, asked of each such column once, as SQLite's
    /// door asks whether a numeric column holds a text. (The type
    /// was taken at its word: on a column holding a nan
    /// `/t/*[::f > 1] | ::f` answered the nan, `@| top(4; ::f) |
    /// ::f` began with it, and `| ::f @| max` answered it.)
    /// PostgreSQL keeps a nan in `real`, `double precision` and
    /// `numeric`.
    pub fn column_catalog_asked(
        &self,
        tables: &[&str],
        numeric: &[String],
    ) -> Result<Vec<(String, bool, bool, bool)>, PostgresError> {
        let mut out = Vec::new();
        for table in tables {
            let one = [*table];
            let typed = match self.catalog.get() {
                Some(held) => held.typed_facts_of(&one),
                None => self.rt.block_on(column_catalog_typed(&self.client, &one))?,
            };
            for (mut fact, data_type) in typed {
                let keeps_nan =
                    matches!(data_type.as_str(), "real" | "double precision" | "numeric");
                if fact.1 && keeps_nan && numeric.contains(&fact.0) {
                    fact.1 = !self.holds_nan(table, &fact.0)?;
                }
                out.push(fact);
            }
        }
        Ok(out)
    }

    /// Whether `column` of `table` holds a nan: one statement, which
    /// an index on the column answers at once (a nan is the greatest
    /// value of its order) and a table without one by a pass over
    /// its rows.
    fn holds_nan(&self, table: &str, column: &str) -> Result<bool, PostgresError> {
        let asked = (table.to_string(), column.to_string());
        if let Some(known) = self.nans.borrow().get(&asked) {
            return Ok(*known);
        }
        let sql = format!(
            "SELECT 1 FROM {} WHERE {} = 'NaN' LIMIT 1",
            quarb_relational::quote_double(table),
            quarb_relational::quote_double(column)
        );
        let found = !self.rt.block_on(self.client.query(&sql, &[]))?.is_empty();
        self.nans.borrow_mut().insert(asked, found);
        Ok(found)
    }

    /// A plan's float sums in the form that adds in key order: see
    /// [`float_sum_forms`].
    pub fn float_sum_forms(
        &self,
        sums: &[quarb_relational::FloatSum<'_>],
    ) -> Result<Vec<Option<String>>, PostgresError> {
        Ok(float_sum_forms_by(self.catalog()?, sums))
    }

    /// Run a plan's statement: see [`raw_query`].
    pub fn raw_query(
        &self,
        sql: &str,
        order: &quarb_relational::PlanOrder<'_>,
        join_left: Option<(&str, &[String])>,
    ) -> Result<(Vec<String>, Vec<Vec<Value>>), PostgresError> {
        self.rt
            .block_on(joined_by_a_unique_key(&self.client, join_left))?;
        let specs = match order.table {
            Some(_) => Some(self.catalog()?.specs.as_slice()),
            None => None,
        };
        self.rt
            .block_on(ordered_statement_on(&self.client, specs, sql, order))
    }
}

impl ArborAdapter for PostgresAdapter {
    // Every trait method, through the relational model: the search
    // fast paths, the plan and its estimate included.
    quarb::forward_arbor_adapter!(model);
}
