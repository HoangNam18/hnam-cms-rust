use rusqlite::{Connection, OpenFlags, params_from_iter, types::Value};
use sea_query::{Alias, Expr, JoinType, Order, Query, SqliteQueryBuilder};
use stats_alloc::{INSTRUMENTED_SYSTEM, Region, StatsAlloc};
use std::{alloc::System, borrow::Cow, hint::black_box, time::Instant};

#[global_allocator]
static GLOBAL: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

#[derive(Debug)]
struct Statement<'a> {
    sql: Cow<'a, str>,
    args: Vec<Value>,
}

fn build<'a>(name: &str, source: &'a str, term: &str, builder: bool) -> Statement<'a> {
    if !builder {
        let args = match name {
            "admin" => vec![
                Value::Text(String::new()),
                Value::Text(term.into()),
                Value::Integer(0),
            ],
            "public" => vec![Value::Text(term.into())],
            _ => vec![],
        };
        return Statement {
            sql: source.into(),
            args,
        };
    }
    let mut q = Query::select();
    let a = || Alias::new("a");
    let r = || Alias::new("r");
    if name == "admin" {
        // Keep production CTEs and rebuild only the matching subquery.
        q.column(sea_query::Asterisk)
            .from(Alias::new("drafts"))
            .and_where(Expr::cust_with_values("(? = '' OR state = ?)", ["", ""]))
            .and_where(Expr::cust_with_values(
                "instr(lower(title), lower(?)) > 0",
                [term],
            ));
    } else {
        q.column((a(), Alias::new("slug")))
            .column((r(), Alias::new("title")))
            .column((a(), Alias::new("published_at")))
            .from_as(Alias::new("articles"), a())
            .join_as(
                JoinType::InnerJoin,
                Alias::new("article_revisions"),
                r(),
                Expr::col((r(), Alias::new("id")))
                    .equals((a(), Alias::new("published_revision_id"))),
            )
            .and_where(Expr::col((a(), Alias::new("published_revision_id"))).is_not_null())
            .order_by((a(), Alias::new("published_at")), Order::Desc)
            .order_by((a(), Alias::new("slug")), Order::Asc);
        if name == "list" {
            q.column((a(), Alias::new("language")))
                .column((a(), Alias::new("translation_id")));
        }
        if name == "public" {
            q.and_where(Expr::cust_with_values(
                "(instr(lower(r.title), lower(?)) > 0 OR instr(lower(r.body), lower(?)) > 0)",
                [term, term],
            ))
            .limit(50);
        }
    }
    let (mut sql, values) = q.build(SqliteQueryBuilder);
    let mut args: Vec<Value> = values
        .0
        .into_iter()
        .map(|v| match v {
            sea_query::Value::String(Some(s)) => Value::Text(*s),
            sea_query::Value::BigUnsigned(Some(n)) => Value::Integer(i64::try_from(n).unwrap()),
            _ => panic!("unexpected parameter {v:?}"),
        })
        .collect();
    if name == "admin" {
        let (left, rest) = source.split_once("SELECT * FROM drafts").unwrap();
        let (_, right) = rest.split_once("), page AS").unwrap();
        sql = format!("{left}{sql}), page AS{}", right.replace("?3", "?"));
        args.push(Value::Integer(0));
    }
    Statement {
        sql: sql.into(),
        args,
    }
}

fn verify(db: &Connection, pair: &[Statement<'_>; 2]) -> rusqlite::Result<()> {
    let mut a = db.prepare(&pair[0].sql)?;
    let mut b = db.prepare(&pair[1].sql)?;
    let count = a.column_count();
    assert_eq!(count, b.column_count());
    let mut left = a.query(params_from_iter(&pair[0].args))?;
    let mut right = b.query(params_from_iter(&pair[1].args))?;
    while let Some(row) = left.next()? {
        let actual = right.next()?.expect("builder returned fewer rows");
        for i in 0..count {
            assert_eq!(row.get_ref(i)?, actual.get_ref(i)?);
        }
    }
    assert!(right.next()?.is_none(), "builder returned extra rows");
    Ok(())
}

fn run(db: &Connection, query: &Statement<'_>) -> rusqlite::Result<usize> {
    let mut stmt = db.prepare(&query.sql)?;
    let mut rows = stmt.query(params_from_iter(&query.args))?;
    let mut n = 0;
    while rows.next()?.is_some() {
        n += 1;
    }
    Ok(n)
}

fn p95(samples: &mut [u128]) -> u128 {
    samples.sort_unstable();
    samples[(samples.len() * 95 - 1) / 100]
}

fn main() -> rusqlite::Result<()> {
    let reps: usize = std::env::args().nth(1).unwrap().parse().unwrap();
    let db = Connection::open_with_flags("fixture.db", OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    for name in ["list", "admin", "public"] {
        let source = std::fs::read_to_string(format!("{name}.sql")).unwrap();
        let terms: &[&str] = if name == "list" {
            &[""]
        } else {
            &["common", "absent", "x' OR 1=1 --%_"]
        };
        for &term in terms {
            let make = |i| build(name, &source, term, i == 1);
            let pair = [make(0), make(1)];
            if !term.is_empty() {
                assert!(!pair[1].sql.contains(term), "term must be bound");
            }
            verify(&db, &pair)?;
            eprintln!("{name} {pair:?}");
            if term.contains('\'') {
                continue;
            }
            let mut times = [Vec::new(), Vec::new()];
            for j in 0..reps {
                for k in 0..2 {
                    let i = (j + k) % 2;
                    let start = Instant::now();
                    let n = run(&db, &pair[i])?;
                    times[i].push(start.elapsed().as_nanos());
                    assert!(n > 0 || term != "common");
                }
            }
            for (i, label) in ["sql", "seaquery"].iter().enumerate() {
                let mut builds = Vec::with_capacity(1000);
                let region = Region::new(GLOBAL);
                for _ in 0..1000 {
                    let start = Instant::now();
                    let query = black_box(make(i));
                    builds.push(start.elapsed().as_nanos());
                    drop(query);
                }
                let allocations = region.change().allocations / 1000;
                println!(
                    "{name},{term},{label},{},{allocations},{}",
                    p95(&mut builds),
                    p95(&mut times[i])
                );
            }
        }
    }
    Ok(())
}
