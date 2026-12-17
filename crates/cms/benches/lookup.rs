use std::{
    env, fs,
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use hnam_cms_rust::{content, revisions};

const SEED: u64 = 0x484e_414d;
const BODY_BYTES: usize = 256;
const DEFAULT_ARTICLES: usize = 10_000;
const DEFAULT_DETAIL_ITERATIONS: usize = 1_000;
const DEFAULT_LIST_ITERATIONS: usize = 100;
const WORDS: [&str; 12] = [
    "article", "archive", "content", "draft", "editor", "garden", "history", "journal", "letter",
    "public", "river", "website",
];

struct Fixture {
    articles: i64,
    published: i64,
    drafts: i64,
    body_bytes: i64,
    database_bytes: u64,
}

struct Stats {
    total: Duration,
    mean: Duration,
    p50: Duration,
    p95: Duration,
}

fn main() -> Result<()> {
    let articles = env_usize("CMS_BENCH_ARTICLES", DEFAULT_ARTICLES);
    let detail_iterations = env_usize("CMS_BENCH_DETAIL_ITERATIONS", DEFAULT_DETAIL_ITERATIONS);
    let list_iterations = env_usize("CMS_BENCH_LIST_ITERATIONS", DEFAULT_LIST_ITERATIONS);

    let directory = tempfile::tempdir().context("create fixture directory")?;
    let database = directory.path().join("benchmark.db");
    let fixture = build_fixture(&database, articles)?;
    let lookups = lookup_slugs(articles);

    println!(
        "fixture seed={SEED} articles={} published={} drafts={} body_bytes={} database_bytes={}",
        fixture.articles,
        fixture.published,
        fixture.drafts,
        fixture.body_bytes,
        fixture.database_bytes
    );
    println!(
        "config body_bytes_each={BODY_BYTES} detail_iterations={detail_iterations} list_iterations={list_iterations}"
    );
    println!("note timings include opening a SQLite connection on each measured operation");

    for slug in &lookups {
        let article = content::get_published(&database, slug)?;
        let article =
            article.with_context(|| format!("published fixture slug {slug} was not found"))?;
        anyhow::ensure!(
            article.summary.slug == *slug,
            "detail lookup returned slug {} for {slug}",
            article.summary.slug
        );
    }

    let mut cursor = 0;
    let detail = measure(detail_iterations, || {
        let slug = &lookups[cursor % lookups.len()];
        cursor += 1;
        let article = content::get_published(&database, slug)?.with_context(|| {
            format!("published fixture slug {slug} was not found during measurement")
        })?;
        anyhow::ensure!(
            article.summary.slug == *slug,
            "detail lookup returned slug {} for {slug}",
            article.summary.slug
        );
        Ok(article)
    })?;
    print_stats("detail_lookup", lookups.len(), detail_iterations, &detail);

    let listing = content::list_published(&database)?;
    anyhow::ensure!(
        listing.len() as i64 == fixture.published,
        "listing returned {} of {} published articles",
        listing.len(),
        fixture.published
    );
    let list = measure(list_iterations, || {
        let listing = content::list_published(&database)?;
        anyhow::ensure!(
            listing.len() as i64 == fixture.published,
            "listing returned {} of {} published articles during measurement",
            listing.len(),
            fixture.published
        );
        Ok(listing)
    })?;
    print_stats(
        "list_published",
        fixture.published as usize,
        list_iterations,
        &list,
    );

    Ok(())
}

fn env_usize(name: &str, default: usize) -> usize {
    env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .filter(|value| *value > 0)
        .unwrap_or(default)
}

fn build_fixture(path: &Path, articles: usize) -> Result<Fixture> {
    let mut connection = content::open_for_write(path)?;
    let mut body_bytes: i64 = 0;
    let mut published_count: i64 = 0;
    for index in 0..articles {
        let slug = slug(index);
        let title = format!("Article {index:05}");
        let body = body(index);
        body_bytes += body.len() as i64;
        content::create_draft(&mut connection, &slug, &title, &body, Default::default())?;
        if index % 2 == 0 {
            revisions::publish(&mut connection, &slug, None, None)?;
            published_count += 1;
        }
    }
    drop(connection);

    Ok(Fixture {
        articles: articles as i64,
        published: published_count,
        drafts: articles as i64 - published_count,
        body_bytes,
        database_bytes: fs::metadata(path)?.len(),
    })
}

fn slug(index: usize) -> String {
    format!("article-{index:05}")
}

fn body(index: usize) -> String {
    let mut state = SEED ^ (index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut body = format!("Article {index:05}. ");
    while body.len() < BODY_BYTES {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        body.push_str(WORDS[(state as usize) % WORDS.len()]);
        body.push(' ');
    }
    body.truncate(BODY_BYTES);
    body
}

fn lookup_slugs(articles: usize) -> Vec<String> {
    let stride = (articles / 200).max(2);
    (0..articles)
        .step_by(stride)
        .filter(|index| index % 2 == 0)
        .map(slug)
        .collect()
}

fn measure<T, F>(iterations: usize, mut operation: F) -> Result<Stats>
where
    F: FnMut() -> Result<T>,
{
    for _ in 0..(iterations / 10).max(1) {
        std::hint::black_box(operation()?);
    }
    let mut samples = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let started = Instant::now();
        std::hint::black_box(operation()?);
        samples.push(started.elapsed());
    }
    Ok(stats(samples))
}

fn stats(mut samples: Vec<Duration>) -> Stats {
    samples.sort_unstable();
    let total = samples.iter().sum::<Duration>();
    Stats {
        total,
        mean: total / samples.len() as u32,
        p50: percentile(&samples, 50),
        p95: percentile(&samples, 95),
    }
}

fn percentile(samples: &[Duration], percent: usize) -> Duration {
    samples[(samples.len() - 1) * percent / 100]
}

fn print_stats(name: &str, records: usize, iterations: usize, stats: &Stats) {
    println!(
        "{name} records={records} samples={iterations} total_ms={:.3} mean_us={:.3} p50_us={:.3} p95_us={:.3}",
        microseconds(stats.total) / 1_000.0,
        microseconds(stats.mean),
        microseconds(stats.p50),
        microseconds(stats.p95)
    );
}

fn microseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000_000.0
}
