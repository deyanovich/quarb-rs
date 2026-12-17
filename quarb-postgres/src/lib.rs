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

use quarb::{AstAdapter, NodeId, Value};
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
        let (client, specs, types) = rt.block_on(async {
            let client = open(config).await?;
            let (specs, types) = Self::introspect(&client).await?;
            Ok::<_, PostgresError>((client, specs, types))
        })?;
        // One row source with an optional WHERE: the whole read, the
        // listing under a pushed-down filter, and the keyed read a
        // step makes (`WHERE key IN (…)`) all derive from it.
        let rt = std::rc::Rc::new(rt);
        let client = std::rc::Rc::new(client);
        let (rt2, client2) = (rt.clone(), client.clone());
        let (rt3, client3) = (rt.clone(), client.clone());
        let model = RelationalModel::lazy_where(
            specs,
            std::rc::Rc::new(
                move |t: usize, spec: &TableSpec, w: Option<&str>, k: Option<usize>| {
                    rt.block_on(Self::fetch_rows(&client, spec, &types[t], w, k))
                        .map_err(|e| e.to_string())
                },
            ),
            filter,
            quarb_relational::quote_double,
        )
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
            .map_err(|e| e.to_string())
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
                .map_err(|e| e.to_string())?;
            let line: String = rows.first().ok_or("an empty plan")?.get(0);
            let n = quarb_relational::plan_number(&line, "rows=").ok_or("no row estimate")?;
            Ok(quarb_relational::planner_estimate(
                n,
                quarb_relational::plan_number(&line, "width="),
                false,
            ))
        }));
        Ok(PostgresAdapter { model })
    }

    /// The catalog: every public table's spec, plus its columns'
    /// catalog types (which decide the `::text` casts at fetch).
    async fn introspect(
        client: &Client,
    ) -> Result<(Vec<TableSpec>, Vec<Vec<String>>), tokio_postgres::Error> {
        let names: Vec<String> = client
            .query(
                &format!(
                    "SELECT table_name FROM information_schema.tables \
                 WHERE table_schema = {SCHEMA} AND table_type = 'BASE TABLE' \
                 ORDER BY table_name"
                ),
                &[],
            )
            .await?
            .iter()
            .map(|r| r.get(0))
            .collect();

        let mut specs = Vec::new();
        let mut all_types = Vec::new();
        for name in names {
            // Columns, in ordinal order, with their catalog types.
            let cols = client
                .query(
                    &format!(
                        "SELECT column_name, data_type, udt_name \
                     FROM information_schema.columns \
                     WHERE table_schema = {SCHEMA} AND table_name = $1 \
                     ORDER BY ordinal_position"
                    ),
                    &[&name],
                )
                .await?;
            let columns: Vec<String> = cols.iter().map(|r| r.get(0)).collect();
            let types: Vec<String> = cols.iter().map(|r| r.get(1)).collect();
            // The type as PostgreSQL names it (`varchar`, `int4`,
            // `timestamptz`; an array's element type behind its
            // underscore), the cells' type trait.
            let column_types: Vec<String> = cols
                .iter()
                .map(|r| r.get::<_, String>(2).trim_start_matches('_').to_string())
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
            let pk_rows = client
                .query(
                    &format!(
                        "SELECT kcu.column_name \
                     FROM information_schema.table_constraints tc \
                     JOIN information_schema.key_column_usage kcu \
                       ON tc.constraint_name = kcu.constraint_name \
                      AND tc.table_schema = kcu.table_schema \
                      AND tc.table_name = kcu.table_name \
                     WHERE tc.table_schema = {SCHEMA} AND tc.table_name = $1 \
                       AND tc.constraint_type = 'PRIMARY KEY' \
                     ORDER BY kcu.ordinal_position"
                    ),
                    &[&name],
                )
                .await?;
            let pk = (pk_rows.len() == 1).then(|| {
                let col: String = pk_rows[0].get(0);
                columns.iter().position(|c| *c == col)
            });
            let pk = pk.flatten();
            // (the declared primary key's columns, in the key's
            // order: the rows come by ordinal position)
            let key: Vec<usize> = pk_rows
                .iter()
                .filter_map(|r| {
                    let col: String = r.get(0);
                    columns.iter().position(|c| *c == col)
                })
                .collect();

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
            let fk_rows = client
                .query(
                    &format!(
                        "SELECT a.attname, cf.relname, af.attname \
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
                       AND c.relname = $1 \
                       AND array_length(con.conkey, 1) = 1 \
                     ORDER BY con.oid, k.ord"
                    ),
                    &[&name],
                )
                .await?;
            let mut fks = Vec::new();
            for r in &fk_rows {
                let from: String = r.get(0);
                let target: String = r.get(1);
                let to: String = r.get(2);
                if let Some(idx) = columns.iter().position(|c| *c == from) {
                    fks.push((idx, target, to));
                }
            }

            specs.push(TableSpec {
                name,
                columns,
                pk,
                key,
                fks,
                json_columns,
                column_types,
            });
            all_types.push(types);
        }
        Ok((specs, all_types))
    }

    /// Stream one table's rows: native types bare, the rest cast to
    /// text; row order follows the key when one names rows.
    async fn fetch_rows(
        client: &Client,
        spec: &TableSpec,
        types: &[String],
        where_sql: Option<&str>,
        limit: Option<usize>,
    ) -> Result<Vec<RowSpec>, tokio_postgres::Error> {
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
        let mut out = Vec::new();
        while let Some(r) = futures_util::TryStreamExt::try_next(&mut stream).await? {
            let values = (0..spec.columns.len())
                .map(|c| cell(&r, c))
                .collect::<Result<Vec<_>, _>>()?;
            let i = out.len() as i64 + 1;
            out.push(RowSpec {
                rowid: Some(i),
                values,
            });
        }
        Ok(out)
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
    let mut catalog = Vec::new();
    for table in tables {
        let cols = client
            .query(
                &format!(
                    "SELECT column_name, data_type, udt_name FROM information_schema.columns \
                     WHERE table_schema = {SCHEMA} AND table_name = $1 \
                     ORDER BY ordinal_position"
                ),
                &[table],
            )
            .await?;
        for r in &cols {
            let name: String = r.get(0);
            let data_type: String = r.get(1);
            let numeric = matches!(
                data_type.as_str(),
                "smallint" | "integer" | "bigint" | "numeric" | "real" | "double precision"
            );
            let json = matches!(data_type.as_str(), "json" | "jsonb");
            // A `char(n)` answers its padding and compares
            // without it ('Mars    ' = 'Mars'); a `citext`
            // compares without its case. Neither compares as the
            // engine reads it.
            // A bytea holds bytes, which to the engine have no
            // text (spec: Bytes): PostgreSQL reads a text literal
            // beside one as bytes and matches them, so no text
            // comparison of such a column is the scan's.
            let udt: String = r.get(2);
            let exact = data_type != "character" && udt != "citext" && data_type != "bytea";
            catalog.push((name, numeric, json, exact));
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

/// [`float_sum_forms`], over a connection that is open and the
/// tables' specs as its door read them.
async fn float_sum_forms_on(
    client: &Client,
    specs: &[TableSpec],
    sums: &[quarb_relational::FloatSum<'_>],
) -> Result<Vec<Option<String>>, PostgresError> {
    let mut forms = Vec::new();
    for s in sums {
        let row = client
            .query_opt(
                &format!(
                    "SELECT data_type FROM information_schema.columns \
                     WHERE table_schema = {SCHEMA} AND table_name = $1 AND column_name = $2"
                ),
                &[&s.table, &s.column],
            )
            .await?;
        let data_type: Option<String> = row.map(|r| r.get(0));
        let value = match data_type.as_deref() {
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
    Ok(forms)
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
    rt: tokio::runtime::Runtime,
    client: Client,
    specs: std::cell::OnceCell<Vec<TableSpec>>,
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
            rt,
            client,
            specs: std::cell::OnceCell::new(),
        })
    }

    /// The tables' specs, read at the first question that needs a
    /// key and kept.
    fn specs(&self) -> Result<&[TableSpec], PostgresError> {
        if self.specs.get().is_none() {
            let (read, _) = self
                .rt
                .block_on(PostgresAdapter::introspect(&self.client))?;
            let _ = self.specs.set(read);
        }
        Ok(self.specs.get().expect("the specs were just read"))
    }

    /// The catalog for a plan's column types: see [`column_catalog`].
    pub fn column_catalog(
        &self,
        tables: &[&str],
    ) -> Result<Vec<(String, bool, bool, bool)>, PostgresError> {
        self.rt.block_on(column_catalog_on(&self.client, tables))
    }

    /// A plan's float sums in the form that adds in key order: see
    /// [`float_sum_forms`].
    pub fn float_sum_forms(
        &self,
        sums: &[quarb_relational::FloatSum<'_>],
    ) -> Result<Vec<Option<String>>, PostgresError> {
        let specs = self.specs()?;
        self.rt
            .block_on(float_sum_forms_on(&self.client, specs, sums))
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
            Some(_) => Some(self.specs()?),
            None => None,
        };
        self.rt
            .block_on(ordered_statement_on(&self.client, specs, sql, order))
    }
}

impl AstAdapter for PostgresAdapter {
    // Every trait method, through the relational model: the search
    // fast paths, the plan and its estimate included.
    quarb::forward_ast_adapter!(model);
}
